"""Rust source and Cargo diagnostic budgets, without compiling firmware."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import idiom_ratchet as ratchet
import check_rust_ports as ports


def tree(source):
    return {"files": {"example.rs": ratchet.scan(source)[0]}, "crates": {}}


class SourceTests(unittest.TestCase):
    def host_indexes(self, source, *owners):
        sites, guards = [], {}
        ratchet.scan(source, sites=sites, guards=guards)
        return ratchet.host_sites(guards, owners or [({"board", "sd-font-catalog"}, set())])

    def test_parallel_platform_does_not_hide_product_sources(self):
        files = {"flash/src/lib.rs", "firmware/board/src/main.rs", "firmware/shared.rs",
                 "test/firmware/card.rs", "firmware-old/a.rs", "other.rs"}
        self.assertEqual(ratchet.independent_sources(files, {"firmware/shared.rs"}),
                         {"flash/src/lib.rs", "firmware/board/src/main.rs"})
        self.assertFalse(ratchet.independent_sources(files, files))

    def test_unsafe_guard_conditions(self):
        for expr in ("test", 'feature = "app-test"', "not(crust_shipping)",
                     'any(test, feature = "app-test")',
                     'all(feature = "app-test", feature = "sd-font-catalog")',
                     'all(not(test), feature = "app-test")'):
            with self.subTest(expr=expr):
                self.assertEqual(self.host_indexes(f"#[cfg({expr})] unsafe fn f() {{}}"), {0})

    def test_unsafe_possible_and_macro_guards(self):
        for code in ('#[cfg(feature = "board")] unsafe fn f() {}',
                     '#[cfg_attr(crust_shipping, cfg(test))] unsafe fn f() {}',
                     'macro_rules! emit { () => { #[cfg(test)] unsafe fn f() {} }; }'):
            with self.subTest(source=code):
                self.assertEqual(self.host_indexes(code), set())

    def test_unsafe_every_owner_must_exclude_the_site(self):
        code = '#[cfg(feature = "board")] unsafe fn f() {}'
        off, possible = (set(), set()), ({"board"}, set())
        self.assertEqual(self.host_indexes(code, off, possible), set())
        self.assertEqual(self.host_indexes(code, off, off), {0})

    def test_unsafe_mixed_edits_ignore_spelling_order(self):
        def inventory(names):
            sites = [("unsafe", name, name) for name in names]
            files = {"f.rs": ratchet.budget.Source(b"", sites, "x", True, frozenset({1}))}
            return files, ratchet.budget.inventory(files)[1]

        before, old = inventory(["a", "b"])
        after, new = inventory(["c", "d"])
        self.assertEqual(ratchet.budget.compare_sites(old, new, before, after)[3], [])

    def test_unsafe_guard_boundaries(self):
        for code in ("#![cfg(test)] unsafe fn f() {}",
                     "#[cfg(test)] mod m { unsafe fn f() {} }",
                     "#[cfg(test)] impl<A, B> T<A, B> { unsafe fn f() {} }",
                     "fn f() { #[cfg(test)] let x = unsafe { a() }; unsafe { b() }; }",
                     "fn f() { #[cfg(test)] { unsafe { a() } } unsafe { b() } }",
                     "fn f() { #[cfg(test)] if let T { x } = t { unsafe { a() } } unsafe { b() } }",
                     "fn f() { match t { #[cfg(test)] T { x } => unsafe { a() }, _ => unsafe { b() } } }"):
            with self.subTest(source=code):
                self.assertEqual(self.host_indexes(code), {0})

    def test_board_only_path_is_independent_until_an_arduino_edge_uses_it(self):
        path = "firmware/card.rs"
        files = {path}
        attrs = [["path", "=", '"firmware/card.rs"']]
        board = ["cfg", "(", "all", "(", "crust_board", ",", "target_os", "=", '"none"', ")", ")"]
        edges = [("card", [board, *attrs], []), ("shared", attrs, [])]
        result = ratchet.module_paths("lib.rs", Path("."), edges, (set(), set()), files)
        self.assertEqual([(p, active) for p, _, active in result], [(path, False), (path, True)])
        self.assertIs(ratchet.condition(["crust_board"], None), None)

    def test_shipping_is_enabled_in_all_firmware_profiles(self):
        self.assertIs(ratchet.condition(["crust_shipping"], (set(), set())), True)
        self.assertIs(ratchet.condition(["not", "(", "crust_shipping", ")"], (set(), set())), False)

    def test_step_label_only_change_obeys_crate_and_scope(self):
        def source(label, crate="x", shipping=True):
            return ratchet.budget.Source(b"", [("unsafe", label, "same digest")], crate, shipping)

        before = {"a.rs": source("old")}
        _, sources = ratchet.budget.inventory(before)
        for target, expected in [(source("new"), (0, 1, 0, 0)),
                                 (source("new", crate="y"), (0, 0, 0, 1)),
                                 (source("old", shipping=False), (0, 0, 0, 1))]:
            with self.subTest(target=target):
                after = {"a.rs": target}
                _, destinations = ratchet.budget.inventory(after)
                groups = ratchet.budget.compare_sites(sources, destinations, before, after)
                self.assertEqual(tuple(map(len, groups)), expected)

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

    def test_feature_condition_on_item_and_module(self):
        shipping = 'feature = "display-uc8253"'
        test = 'feature = "app-test"'
        oracle = 'feature = "ui-oracle"'
        for condition, gated in [
            (f"any({shipping}, {test})", False),
            ("test", False),
            (f"any({test}, test)", True),
            (f"any(test, {test})", True),
            ('any(test, feature = "legacy-reader-oracles")', True),
            (f'all(not(feature = "vector-fonts"), any(test, {test}))', True),
            (f'any(not(target_os = "none"), {test})', True),
            (f"any(not(crust_shipping), {test})", True),
            (f'any({test}, not(feature = "sd-font-catalog"))', False),
            (f'any(test, {test}, feature = "vector-fonts")', False),
            (f"any(all(test, {test}), not({test}))", False),
            (f"all({shipping}, {test})", True),
            (test, True),
            (f"any({test}, {oracle},)", True),
            (f"not(not({test}))", True),
            (f"not(all(not({test}), {shipping}))", False),
            (f"not(any(not({test}), {shipping}))", True),
        ]:
            cfg = f"#[cfg({condition})]\n"
            with self.subTest(condition=condition):
                item, _, _ = ratchet.scan(cfg + "fn draw() {}")
                self.assertEqual(item.get("test_lines", 0), 2 if gated else 0)
            with self.subTest(module=condition):
                _, mods, _ = ratchet.scan(cfg + "mod view;")
                self.assertEqual(mods, [("view", None, gated)])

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

    def test_counts_alone_cannot_authorize_callback_moves(self):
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


class CommandFixture(unittest.TestCase):
    reason = "// SAFETY(unsafe_code): The host-only driver lends its input bytes for the call.\n"

    @classmethod
    def setUpClass(cls):
        # Only the initial commit, report and lock are identical. Each test
        # mutates a private copy, including its own index and history.
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.template = Path(tmp.name)
        fixture = cls()
        fixture.paths(cls.template)
        fixture.initialize()

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.paths(Path(tmp.name))
        shutil.copytree(self.template, self.root, dirs_exist_ok=True)

    def paths(self, root):
        self.root = root
        self.report = self.root / "clippy.jsonl"
        self.lock = self.root / ratchet.LOCK
        self.source = self.root / "rust/crates/x/src/lib.rs"

    def initialize(self):
        self.source.parent.mkdir(parents=True)
        (self.root / "scripts").mkdir()
        (self.root / "test").mkdir()
        (self.root / "platformio.ini").write_text("[env:x]\nextra_scripts = pre:scripts/build_rust.py\n")
        (self.root / "scripts/build_rust.py").write_text('command += ["-p", "x"]\nfeatures = ["ui-oracle"]')
        (self.root / "rust/Cargo.toml").write_text('[workspace]\nmembers = ["crates/x"]\n')
        (self.source.parents[1] / "Cargo.toml").write_text('[package]\nname="x"\n')
        self.source.write_text('unsafe fn f() {}')
        self.git("init", "-q")
        self.commit()
        self.diagnostics("old")
        self.run_tool("update", "--clippy", self.report)

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True)

    def commit(self):
        self.git("add", "rust", "test", "scripts", "platformio.ini")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")

    def diagnostics(self, lint, bare=0):
        target = {"name": "x", "kind": ["lib"]}
        operation = dict(reason="compiler-message", target=target,
                         message=dict(level="warning", code=dict(code="E0133")))
        self.report.write_text(json.dumps(dict(reason="compiler-artifact", target=target)) + "\n" +
            (json.dumps(operation) + "\n") * bare + json.dumps({"reason": "compiler-message", "message": {
            "level": "warning", "code": {"code": "clippy::" + lint}}}) +
            '\n{"reason":"build-finished","success":true}\n')

    def run_tool(self, *args, status=0):
        result = subprocess.run([sys.executable, SCRIPTS / "idiom_ratchet.py", *args],
                                cwd=self.root, text=True, capture_output=True)
        self.assertEqual(result.returncode, status, result.stderr)
        return result


class BareOperationTests(CommandFixture):
    def test_rise_requires_own_card_and_fall_is_free(self):
        self.commit()
        self.diagnostics("old", 1)
        for command in ("check", "update"):
            err = self.run_tool(command, "--clippy", self.report, status=1).stderr
            self.assertIn("bare_ops:x", err)
        lock = ratchet.read_lock(self.lock)
        lock["production"]["bare_ops"]["x"] = 1
        ratchet.write_lock(self.lock, lock)
        self.commit()
        self.assertIn("bare_ops:x", self.run_tool("step", "HEAD^", status=1).stderr)
        path = self.root / ratchet.budget.ALLOWANCES / "bare.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(dict(unit="x", counter="bare_ops:x", amount=1, reason="one read")))
        self.commit()
        self.run_tool("step", "HEAD~2")
        self.diagnostics("old")
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        self.run_tool("step", "HEAD^")

    def test_missing_or_failed_compiler_output(self):
        for report in ("", '{"reason":"build-finished","success":false}',
                       '{"reason":"build-finished","success":true}'):
            self.report.write_text(report)
            self.assertIn("Clippy", self.run_tool("update", "--clippy", self.report, status=1).stderr)


class CallerTests(CommandFixture):
    def test_all_kinds_and_guarded_references(self):
        names = ("live", "internal", "foreign", "fixture", "guarded", "unused")
        self.source.write_text("".join(f'#[no_mangle] pub fn {name}() {{}}\n' for name in names)
                               + 'fn read() { internal() } #[cfg(test)] fn probe() { fixture() }'
                               + 'mod other { extern "C" { fn foreign(); } fn call() { foreign() } }')
        native = self.root / "src/calls.cpp"
        native.parent.mkdir()
        native.write_text("void unused(); // unused()\nvoid f() { live(); }\n"
                          "#ifdef XP_APP_TEST\nvoid g() { guarded(); }\n#endif\n"
                          "#ifndef ARDUINO\nvoid h() { fixture(); }\n#endif\n")
        self.git("add", "src")
        self.commit()
        self.run_tool("update", "--clippy", self.report)
        record = ratchet.read_lock(self.lock)["production"]["export_callers"]
        self.assertEqual(record["counts"], dict(native=1, rust=1, extern=1, tests=2, none=1))
        self.assertEqual(record["names"], {"rust": ["internal"], "extern": ["foreign"],
                                           "tests": ["fixture", "guarded"], "none": ["unused"]})
        self.run_tool("check")
        original = native.read_text()
        native.write_text(original.replace("live();", ""))
        self.assertIn("export_none live", self.run_tool("check", status=1).stderr)
        self.git("add", "src")
        self.commit()
        self.assertIn("lib.rs: new export_none live", self.run_tool("step", "HEAD^", status=1).stderr)
        card = self.root / ratchet.budget.ALLOWANCES / "caller.json"
        card.parent.mkdir(parents=True)
        card.write_text(json.dumps(dict(unit="x", counter="export_none", amount=1, reason="ABI reserved")))
        self.commit()
        self.run_tool("step", "HEAD~2")
        native.write_text(original)
        self.git("add", "src")
        self.commit()
        self.run_tool("step", "HEAD^")


class MergeTests(CommandFixture):
    def merge(self, name):
        self.git("checkout", "-qb", name)
        self.commit()
        self.git("checkout", "-q", "-")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "-c", "commit.gpgsign=false", "merge", "-q", "--no-ff", "-m", name, name)

    def test_credits_end_at_merge(self):
        self.source.write_text("unsafe fn f() {} unsafe fn added() {}")
        path = self.root / ratchet.budget.ALLOWANCES / "first.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(dict(unit="first", counter="unsafe", amount=1, reason="adapter")))
        self.merge("first")
        self.source.write_text("unsafe fn added() {}")
        self.merge("second")
        # As one segment the deletion would absorb the addition, leaving an unused card.
        lines = self.run_tool("step", "HEAD~2").stdout.splitlines()
        self.assertEqual([line.split()[2:] for line in lines], [["first", "PASS"], ["second", "PASS"]])
        self.git("reset", "--soft", "HEAD~2")
        self.commit()
        self.assertIn("allowance 1 exceeds new items 0", self.run_tool("step", "HEAD^", status=1).stderr)

    def test_later_fall_cannot_fund_earlier_rise(self):
        self.source.write_text("unsafe fn f() {} unsafe fn added() {}")
        self.merge("first")
        self.source.write_text("unsafe fn added() {}")
        self.merge("second")
        result = self.run_tool("step", "HEAD~2", status=1)
        self.assertIn("new unsafe", result.stderr)
        self.assertIn("second PASS", result.stdout)
        self.assertIn("not a first-parent ancestor", self.run_tool("step", "first", status=1).stderr)


class ReplacementTests(CommandFixture):
    def test_unsafe_host_replacement_cannot_pay_for_shipping(self):
        self.change_painter("#[cfg(test)] unsafe fn a() {}", "unsafe fn b() {}")
        self.replacement(counter="unsafe")
        failure = self.run_tool("update", "--clippy", self.report, status=1)
        self.assertIn("new unsafe shipping", failure.stderr)

    def replacement(self, *, amount=1, counter="extern_c_fns", path="leaf.rs"):
        card = self.root / ratchet.budget.REPLACEMENTS / "P1.json"
        card.parent.mkdir(parents=True, exist_ok=True)
        card.write_text(json.dumps(dict(unit="P1", reason="share typed painter", amount=amount,
                                        counter=counter, path="rust/crates/x/src/" + path)))
        self.git("add", str(card))
        return card

    def change_painter(self, original='extern "C" fn old() {}', new='extern "C" fn new() {}'):
        self.source.write_text(original)
        self.commit()
        self.source.write_text("mod leaf;")
        self.source.with_name("leaf.rs").write_text(self.reason + new)

    def test_replacement_pays_only_for_the_named_destination(self):
        self.change_painter()
        self.assertIn("extern_c_fns 0 -> 1", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        card = self.replacement()
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        self.run_tool("check")
        result = json.loads(self.run_tool("step", "HEAD^", "--json").stdout)
        self.assertEqual(result["replacement_cards"], [json.loads(card.read_text())])
        self.assertEqual(result["allowances"], [])
        self.source.write_text('mod leaf; extern "C" fn again() {}')
        self.source.with_name("leaf.rs").write_text(self.reason)
        self.assertIn("extern_c_fns 0 -> 1", self.run_tool("update", "--clippy", self.report, status=1).stderr)

    def test_replacement_cannot_pay_for_a_copy_or_an_addition(self):
        self.change_painter()
        self.replacement()
        self.source.write_text('mod leaf; extern "C" fn old() {}')
        leaf = self.source.with_name("leaf.rs")
        for name in ("old", "different"):
            leaf.write_text(self.reason + f'extern "C" fn {name}() {{}}')
            failure = self.run_tool("update", "--clippy", self.report, status=1)
            self.assertIn("new extern_c_fns", failure.stderr)
            self.assertIn("unused replacement", failure.stderr)

    def test_replacement_requires_a_live_pair_and_exact_amount(self):
        self.change_painter()
        self.replacement(amount=2)
        self.assertIn("exceeds pairs", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        self.replacement(path="absent.rs")
        self.assertIn("unused replacement", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        self.replacement(counter="unsafe_lines")
        self.assertIn("cannot replace", self.run_tool("update", "--clippy", self.report, status=1).stderr)

    def test_replacement_with_rising_totals_even_with_allowance(self):
        self.change_painter(new='extern "C" fn new() {} extern "C" fn extra() {}')
        self.replacement()
        path = self.root / ratchet.budget.ALLOWANCES / "extra.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(dict(unit="P1", reason="extra", counter="extern_c_fns", amount=1)))
        self.git("add", str(path))
        errors = self.run_tool("update", "--clippy", self.report, status=1).stderr
        self.assertIn("when production extern_c_fns rises", errors)
        self.assertIn("when x extern_c_fns rises", errors)

    def test_replacement_never_grants_derived_budget(self):
        self.change_painter(original="fn old() { unsafe { a() } }",
                            new="fn new() { unsafe { b();\n c(); } }")
        self.replacement(counter="unsafe")
        errors = self.run_tool("update", "--clippy", self.report, status=1).stderr
        for key in ("unsafe_lines", "unsafe_statements", "largest_block"):
            self.assertIn("total " + key, errors)

    def test_prior_replacement_cannot_be_reused(self):
        self.change_painter()
        self.replacement()
        self.commit()
        self.source.write_text('mod leaf; extern "C" fn second() {}')
        self.commit()
        self.source.write_text('mod leaf;')
        self.source.with_name("leaf.rs").write_text(
            self.reason + 'extern "C" fn new() {} extern "C" fn moved() {}')
        failure = self.run_tool("update", "--clippy", self.report, status=1)
        self.assertIn("extern_c_fns 1 -> 2", failure.stderr)


class CommandTests(CommandFixture):
    def test_unsafe_host_edit_requires_an_allowance(self):
        self.source.write_text("#[cfg(test)] unsafe fn f() {}")
        self.commit()
        self.source.write_text("unsafe fn g() {}")
        failure = self.run_tool("update", "--clippy", self.report, status=1)
        self.assertIn("new unsafe shipping", failure.stderr)
        card = self.root / ratchet.budget.ALLOWANCES / "shipping.json"
        card.parent.mkdir(parents=True)
        card.write_text(json.dumps(dict(unit="P1", reason="device hook", counter="unsafe", amount=1)))
        self.git("add", str(card))
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        step = json.loads(self.run_tool("step", "HEAD^", "--json").stdout)
        self.assertEqual(step["before"]["total"]["unsafe_host"], 1)
        self.assertEqual(step["after"]["total"]["unsafe_shipping"], 1)
        self.assertIn("new unsafe shipping", self.run_tool("compare", "HEAD^", "HEAD", status=1).stderr)

    def test_unsafe_guard_change_and_deletions(self):
        self.source.write_text("#[cfg(not(crust_shipping))] unsafe fn f() {}")
        data = json.loads(self.run_tool("update", "--clippy", self.report, "--json").stdout)
        total = data["after"]["total"]
        self.assertEqual((total["unsafe"], total["unsafe_shipping"], total["unsafe_host"]), (1, 0, 1))
        self.commit()
        self.source.write_text("unsafe fn f() {}")
        self.assertIn("new unsafe shipping", self.run_tool("check", status=1).stderr)
        self.source.write_text("")
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        self.run_tool("step", "HEAD^")
        self.run_tool("step", "HEAD~2")

    def test_unsafe_split_preserves_scope_and_charges_host_copies(self):
        self.source.write_text("#[cfg(test)] unsafe fn f() {}")
        self.commit()
        self.source.write_text("mod leaf;")
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text(self.reason + "unsafe fn f() {}")
        failure = self.run_tool("update", "--clippy", self.report, status=1)
        self.assertIn("new unsafe shipping", failure.stderr)
        leaf.write_text(self.reason + "#[cfg(test)] unsafe fn f() {}")
        self.run_tool("update", "--clippy", self.report)
        self.source.write_text("mod leaf; #[cfg(test)] unsafe fn f() {}")
        self.assertIn("new unsafe", self.run_tool("check", status=1).stderr)

    def move_leaf(self):
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text('''extern "C" { fn read(); }
#[no_mangle] pub extern "C" fn send() { unsafe { read(); } }
struct Row { callback: fn(), data: *const u8 }
''')
        self.source.write_text("mod leaf;")
        self.commit()
        moved = leaf.with_name("moved.rs")
        leaf.rename(moved)
        self.source.write_text("mod moved;")
        return moved

    def test_move_retains_identity_and_multiplicity(self):
        moved = self.move_leaf()
        original = moved.read_text()
        self.run_tool("update", "--clippy", self.report)
        data = json.loads(self.run_tool("check", "--json").stdout)
        self.assertCountEqual([m["counter"] for m in data["moves"]], ratchet.budget.KINDS)
        self.assertTrue(all(m["from"].endswith("leaf.rs") and m["to"].endswith("moved.rs")
                            for m in data["moves"]))
        moved.write_text(self.reason + original + original)
        result = self.run_tool("update", "--clippy", self.report, status=1)
        for counter in ratchet.budget.KINDS:
            self.assertIn("new " + counter, result.stderr)

    def test_step_uses_committed_sources_and_ignores_forged_lock(self):
        self.source.write_text(self.unsafe * 2)
        lock = ratchet.read_lock(self.lock)
        lock["production"]["files"]["rust/crates/x/src/lib.rs"] = ratchet.scan(self.source.read_text())[0]
        ratchet.write_lock(self.lock, lock)
        self.assertIn("new unsafe", self.run_tool("check", status=1).stderr)
        self.commit()
        self.source.write_text("")
        data = json.loads(self.run_tool("step", "HEAD^", "--json", status=1).stdout)
        self.assertTrue(any("new unsafe" in e for e in data["errors"]))

    def test_step_spends_only_new_exact_allowances(self):
        path = self.root / ratchet.budget.ALLOWANCES / "P1.json"
        path.parent.mkdir(parents=True)
        self.source.write_text("unsafe fn f() {} unsafe fn g() {}")
        base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.root, text=True).strip()
        for reason, amount, status in [(" ", 1, 1), ("adapter", 2, 1), ("adapter", 1, 0)]:
            path.write_text(json.dumps(dict(reason=reason, unit="P1", counter="unsafe", amount=amount)))
            self.commit()
            result = self.run_tool("step", base, "HEAD", "--details", status=status)
        self.assertIn("workspace unsafe 1 2 1 0 1", result.stdout)
        self.assertIn("allowance P1 unsafe 1 adapter", result.stdout)
        data = json.loads(self.run_tool("step", base, "--json").stdout)
        self.assertEqual(data["allowances"], [json.loads(path.read_text())])
        self.source.write_text(self.source.read_text() + " unsafe fn h() {}")
        self.commit()
        self.run_tool("step", "HEAD^", status=1)

    def test_step_edit_and_strict_check(self):
        self.source.write_text("unsafe fn renamed() { let _ = 1; }")
        self.run_tool("check")
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        self.run_tool("check")
        result = self.run_tool("step", "HEAD^", "--details")
        edit, = [line for line in result.stdout.splitlines() if line.startswith("edit unsafe ")]
        self.assertEqual(edit.count("rust/crates/x/src/lib.rs"), 2)
        self.assertIn("fn f", edit)
        self.assertIn("fn renamed", edit)
        self.source.write_text("unsafe fn a() {} unsafe fn b() {}")
        for action in ("check", "update"):
            result = self.run_tool(action, "--clippy", self.report, status=1)
            self.assertEqual(result.stderr.count("new unsafe"), 1)
        self.commit()
        result = self.run_tool("step", "HEAD^", "--details", status=1)
        self.assertEqual(result.stderr.count("new unsafe"), 1)
        self.assertEqual(result.stdout.count("edit unsafe "), 1)

    def test_strict_lock_detects_redistribution_with_unchanged_totals(self):
        leaf = self.source.with_name("leaf.rs")
        self.source.write_text("mod leaf; unsafe fn f() {}")
        leaf.write_text(self.reason)
        self.run_tool("update", "--clippy", self.report)
        self.commit()
        self.source.write_text("mod leaf;")
        leaf.write_text(self.reason + "unsafe fn f() {}")
        self.assertIn("counts changed", self.run_tool("check", status=1).stderr)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")

    def test_move_does_not_cover_renamed_export(self):
        self.source.write_text(self.unsafe + self.export)
        self.commit()
        self.source.write_text("mod leaf;")
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text(self.reason + self.unsafe)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")
        leaf.write_text(self.reason + self.unsafe + self.export.replace("callback", "other"))
        for action in ("check", "update"):
            result = self.run_tool(action, "--clippy", self.report, status=1)
            for counter in ("exports", "extern_c_fns"):
                self.assertIn(f"leaf.rs: {counter} 0 -> 1", result.stderr)
        self.commit()
        self.assertIn("new export_none other", self.run_tool("step", "HEAD^", status=1).stderr)
        card = self.root / ratchet.budget.ALLOWANCES / "rename.json"
        card.parent.mkdir(parents=True)
        card.write_text(json.dumps(dict(unit="x", counter="export_none", amount=1, reason="rename")))
        self.commit()
        result = self.run_tool("step", "HEAD~2", "--details")
        for match in ("move unsafe", "replacement exports", "replacement extern_c_fns"):
            self.assertIn(match, result.stdout)

    def test_existing_file_gets_only_two_move_credits(self):
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text(self.reason)
        moved = "unsafe fn f() {} unsafe fn g() {}"
        self.source.write_text("mod leaf; " + moved + " unsafe fn h() {}")
        self.commit()
        self.source.write_text("mod leaf;")
        leaf.write_text(self.reason + moved + " unsafe fn renamed() {}")
        for action in ("check", "update"):
            result = self.run_tool(action, "--clippy", self.report, status=1)
            self.assertIn("leaf.rs: unsafe 2 -> 3", result.stderr)
        leaf.write_text(self.reason + moved)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")

    def test_import_rise_in_existing_file_uses_source_counts(self):
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text(self.reason + 'extern "C" { fn original(); }')
        self.source.write_text('mod leaf; extern "C" { fn read(); }')
        self.commit()
        self.source.write_text("mod leaf;")
        leaf.write_text(self.reason + 'extern "C" { fn original(); fn renamed(); }')
        for action in ("check", "update"):
            result = self.run_tool(action, "--clippy", self.report, status=1)
            self.assertIn("leaf.rs: imports 1 -> 2", result.stderr)
        leaf.write_text(self.reason + 'extern "C" { fn original(); fn read(); }')
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")

    def test_stale_lock_with_unchanged_sources(self):
        lock = ratchet.read_lock(self.lock)
        lock["production"]["files"]["rust/crates/x/src/lib.rs"]["unsafe"] = 2
        ratchet.write_lock(self.lock, lock)
        self.assertIn("counts changed", self.run_tool("check", status=1).stderr)

    def test_replacement_can_split_into_new_file_only(self):
        self.source.write_text("mod leaf;")
        leaf = self.source.with_name("leaf.rs")
        leaf.write_text(self.reason + self.unsafe)
        self.run_tool("update", "--clippy", self.report)
        self.assertIn("replacement unsafe", self.run_tool("check").stdout)
        self.commit()
        self.source.write_text("mod leaf; unsafe fn other() {}")
        leaf.write_text(self.reason)
        for action in ("check", "update"):
            result = self.run_tool(action, "--clippy", self.report, status=1)
            self.assertIn("lib.rs: unsafe 0 -> 1", result.stderr)

    def test_step_move_then_edit_then_replacement(self):
        leaf = self.source.with_name("leaf.rs")
        self.source.write_text("mod leaf; unsafe fn f() {} unsafe fn g() {} unsafe fn h() {}")
        leaf.write_text(self.reason)
        self.commit()
        self.source.write_text("mod leaf; unsafe fn z() {}")
        leaf.write_text(self.reason + "unsafe fn f() {} unsafe fn a() {}")
        self.commit()
        data = json.loads(self.run_tool("step", "HEAD^", "--json").stdout)
        compared = json.loads(self.run_tool("compare", "HEAD^", "HEAD", "--json", status=1).stdout)
        for group in ("moves", "edits", "replacements"):
            self.assertEqual(compared[group], data[group])
        move, = data["moves"]
        edit, = data["edits"]
        replacement, = data["replacements"]
        self.assertIn("fn f", move["item"])
        self.assertIn("fn z", edit["item"])
        self.assertIn("fn a", replacement["item"])
        self.assertTrue(replacement["from"].endswith("lib.rs"))
        self.assertTrue(replacement["to"].endswith("leaf.rs"))
        self.assertCountEqual([edit["old_item"], replacement["old_item"]],
                              ["unsafe fn g ( ) { }", "unsafe fn h ( ) { }"])

    def test_step_cross_crate_allowances_with_falling_total(self):
        other = self.root / "rust/crates/crust-app"
        (other / "src").mkdir(parents=True)
        (other / "Cargo.toml").write_text('[package]\nname="crust-app"\n')
        target = other / "src/lib.rs"
        target.write_text(self.reason)
        self.source.write_text("unsafe fn f() {} unsafe fn g() {} unsafe fn h() {}")
        self.commit()
        base = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=self.root, text=True).strip()
        self.source.write_text("")
        target.write_text(self.reason + "unsafe fn a() {} unsafe fn b() {}")
        self.commit()
        self.assertEqual(self.run_tool("step", base, status=1).stderr.count("new unsafe"), 2)
        path = self.root / ratchet.budget.ALLOWANCES / "P1.json"
        path.parent.mkdir(parents=True)
        for amount, status, message in [(1, 1, "new unsafe"), (3, 1, "exceeds"), (2, 0, "")]:
            path.write_text(json.dumps(dict(reason="adapter", unit="P1", counter="unsafe", amount=amount)))
            self.commit()
            result = self.run_tool("step", base, "--details", status=status)
            if status:
                self.assertIn(message, result.stderr)
            else:
                self.assertEqual(result.stderr, "")
        self.assertIn("workspace unsafe 3 2 -1 0 2", result.stdout)

    def test_step_fixture_cannot_fund_production(self):
        fixture = self.source.parents[1] / "tests/host.rs"
        fixture.parent.mkdir()
        fixture.write_text(self.reason + self.unsafe)
        self.commit()
        fixture.write_text(self.reason)
        self.source.write_text("unsafe fn f() {}" + self.unsafe)
        self.commit()
        self.assertIn("new unsafe", self.run_tool("step", "HEAD^", status=1).stderr)
        self.source.write_text("unsafe fn f() {}")
        fixture.write_text(self.reason + self.unsafe)
        self.commit()
        self.assertIn("new unsafe", self.run_tool("step", "HEAD^", status=1).stderr)

    def test_step_changed_contract_pair_is_new(self):
        folder = self.root / "scripts/rust_ports"
        folder.mkdir()
        for name in ports.CONTRACTS.values():
            (folder / name).write_text("")
        path = folder / "ports.lock"
        path.write_text("A f")
        self.commit()
        path.write_text("A g")
        self.commit()
        self.assertIn("new routes A g", self.run_tool("step", "HEAD^", status=1).stderr)

    def test_allowance_must_be_staged_for_lock_preparation(self):
        self.source.write_text("unsafe fn f() {} unsafe fn g() {}")
        path = self.root / ratchet.budget.ALLOWANCES / "P2.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(dict(counter="unsafe", unit="P2", reason="test adapter", amount=1)))
        self.run_tool("update", "--clippy", self.report, status=1)
        self.git("add", path)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check", status=1)
        self.commit()
        self.run_tool("step", "HEAD^")
        self.run_tool("check")

    def test_grandfathered_file_can_move_only_unchanged_from_git(self):
        path = self.legacy()
        self.commit()
        moved = path.rename(path.with_name("moved.rs"))
        self.run_tool("update", "--clippy", self.report)
        self.assertEqual(ratchet.read_lock(self.lock)["grandfathered"], ["test/moved.rs"])
        self.run_tool("check")
        moved.write_text(self.unsafe + self.export.replace("callback", "other"))
        self.run_tool("check", status=1)
        self.commit()
        self.run_tool("step", "HEAD^", status=1)

    def test_layers_and_finish_are_independent(self):
        layers = ratchet.budget.inputs(None)[0]
        app = "crust-app"
        def check(dep):
            return list(ratchet.budget.edge_errors({}, {app: [dep]}, layers))

        self.assertFalse(check("crust-platform"))
        self.assertTrue(check("other"))
        layers["allowed"][app].append("crust-sys")
        self.assertIn("forbidden", check("crust-platform")[0])
        files = {"app.rs": (b"", [("unsafe", "unsafe {}", "id")], app, True)}
        result, errors, _ = ratchet.budget.evaluate(files, files, "HEAD", None)
        self.assertFalse(errors)
        row, = [r for r in result["rows"] if r["crate"] == app and r["counter"] == "unsafe"]
        self.assertEqual((row["tip"], row["finish"]), (1, "zero"))

    def test_simulator_is_host_but_still_budgeted(self):
        sim = self.root / "rust/crates/crust-sim"
        (sim / "src").mkdir(parents=True)
        (sim / "Cargo.toml").write_text('[package]\nname="crust-sim"\n')
        source = sim / "src/lib.rs"
        source.write_text("use std::io;")
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")
        source.write_text(self.reason + self.unsafe)
        self.assertIn("new unsafe", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        self.assertIn("--exclude", ratchet.CLIPPY)
        self.assertEqual(ratchet.CLIPPY[ratchet.CLIPPY.index("--exclude") + 1], "crust-sim")

    def test_forged_port_lock_and_policy(self):
        folder = self.root / "scripts/rust_ports"
        folder.mkdir()
        for name in ports.CONTRACTS.values():
            (folder / name).write_text("")
        self.commit()
        command = [sys.executable, SCRIPTS / "check_rust_ports.py", "--contracts-only", "HEAD"]
        subprocess.run(command, cwd=self.root, check=True, capture_output=True)
        for name, addition in [("ports.lock", "A f"), ("dynamic.lock", "A.slot f"),
                               ("policy.txt", "import g # example")]:
            (folder / name).write_text(addition)
            result = subprocess.run(command, cwd=self.root, capture_output=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn("new ", self.run_tool("check", status=1).stderr)
            (folder / name).write_text("")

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

    def test_operations_merge_changes_only_the_blocks(self):
        self.source.write_text("""
            unsafe fn send(p: *mut u8) {
                unsafe { p.write(1); }
                unsafe { p.add(1).write(2); }
            }
        """)
        self.commit()
        before = self.run_tool("operations", "HEAD").stdout
        self.source.write_text("unsafe fn send(p: *mut u8) { unsafe { p.write(1); p.add(1).write(2); } }")
        self.assertEqual(self.run_tool("operations", "HEAD").stdout, before)
        after = self.run_tool("operations").stdout
        self.assertEqual(after, self.run_tool("operations").stdout)
        transcript = []
        for report in map(json.loads, (before, after)):
            file = report["files"]["rust/crates/x/src/lib.rs"]
            self.assertEqual(report["totals"], report["crates"]["x"])
            self.assertEqual(report["totals"], file["totals"])
            totals = file["totals"]["product"]
            transcript.append((totals["blocks"], totals["operations"],
                               [(s["kind"], s["operations"], sum(s["direct"].values())) for s in file["sites"]]))
        self.assertEqual(transcript, [
            (2, 3, [("functions", 3, 0), ("blocks", 1, 1), ("blocks", 2, 2)]),
            (1, 3, [("functions", 3, 0), ("blocks", 3, 3)]),
        ])

    def test_operations_cfg_split_and_external_module(self):
        (self.source.parent / "observer.rs").write_text("unsafe fn probe(p: *mut u8) { *p = 0; }")
        old_lock = self.lock.read_bytes()
        transcript = []
        for cfg in ("not(test)", "test"):
            self.source.write_text(f"""
                #[cfg(feature = "app-test")] mod observer;
                #[cfg({cfg})] unsafe fn f(p: *const u8) -> u8 {{ p.add(2).read() }}
                #[cfg(feature = "ui-oracle")] fn g(p: *const u8) {{
                    unsafe {{ #[cfg(test)] p.read(); p.read(); }}
                }}
            """)
            data = json.loads(self.run_tool("operations").stdout)
            transcript.append([data["totals"][scope]["operations"] for scope in ("product", "host")])
            file = data["files"]["rust/crates/x/src/observer.rs"]
            self.assertEqual(file["sites"][0]["scope"], "host")
        self.assertEqual(transcript, [[3, 2], [1, 4]])
        self.assertEqual(old_lock, self.lock.read_bytes())
        self.run_tool("check", status=1)
        self.run_tool("operations", "missing-revision", status=1)

    def test_operation_kinds_and_safe_lookalikes(self):
        self.source.write_text(r'''
            union U { value: usize }
            static mut STATE: usize = 0;
            type Callback = unsafe extern "C" fn();
            extern "C" { fn native(); }
            unsafe fn local<T: Copy, V>(p: *const T, n: usize) { *p; n * 2; }
            fn safe() {}
            unsafe extern "C" fn f(p: *mut usize, mut u: U, r: &usize, call: Callback) {
                let ignored = r#"*p = STATE; p.add(1); unsafe { native() }"#;
                // A safe reference and a type are not operations.
                let q: *const usize = p; let n = *r; safe();
                STATE = *p;
                u.value = p.read();
                p.add(1).write(u.value);
                native(); call(); local::<usize, usize>(q, n);
                let b: [u8; 4] = core::mem::transmute::<u32, _>(42);
            }
        ''')
        sites = json.loads(self.run_tool("operations").stdout)["files"]["rust/crates/x/src/lib.rs"]["sites"]
        self.assertEqual([(s["function"], s["direct"]) for s in sites], [
            ("local", {"dereference": 1}),
            ("f", {"static_mut": 1, "dereference": 1, "pointer_io": 2, "pointer_arithmetic": 1,
                   "union_read": 1, "unsafe_call": 3, "transmute": 1}),
        ])

    def test_operation_declarations_fields_and_nested_functions(self):
        (self.source.parent / "foreign.rs").write_text("pub unsafe fn run() {}")
        self.source.write_text("""
            mod foreign;
            trait T { unsafe fn declaration(); }
            union U { index: usize }
            struct Context<'a> {
                #[cfg(test)] log: unsafe fn(),
                call: unsafe fn(),
                source: &'a usize, payload: U,
            }
            unsafe fn outer<A, B>(ctx: &Context<'_>, out: *mut usize) {
                fn safe() { unsafe { foreign::run(); } }
                *out = *ctx.source;
                (ctx.call)();
                let x = ctx.payload.index;
                #[cfg(test)] (ctx.log)();
            }
            #[cfg(test)] unsafe fn host<A, B>(p: *mut u8) { *p = 1; }
        """)
        report = json.loads(self.run_tool("operations").stdout)
        file = report["files"]["rust/crates/x/src/lib.rs"]
        self.assertTrue(file["production"])
        self.assertEqual([(s["function"], s["scope"], s["operations"], s.get("host_operations", 0))
                          for s in file["sites"]], [
            ("declaration", "product", 0, 0),
            ("outer", "product", 4, 1),
            ("safe", "product", 1, 0),
            ("host", "host", 1, 0),
        ])
        self.assertEqual(file["sites"][1]["direct"], {"dereference": 1, "union_read": 1, "unsafe_call": 2})
        self.assertEqual([file["totals"][s]["operations"] for s in ("product", "host")], [4, 2])
        self.assertEqual([file["totals"][s]["tokens"] for s in ("product", "host")], [4, 2])

    def test_compare_paired_clippy(self):
        base = self.root / "base.jsonl"
        base.write_bytes(self.report.read_bytes())
        self.diagnostics("new")
        result = self.run_tool("compare", "HEAD", "HEAD", "--base-clippy", base,
                               "--clippy", self.report, status=1)
        self.assertIn("clippy::new: 0 -> 1", result.stderr)
        self.run_tool("compare", "HEAD", "HEAD", "--clippy", self.report, status=2)

    def check_test_lines_card(self, amount, rise):
        card = self.root / ratchet.budget.ALLOWANCES / "loan.json"
        card.parent.mkdir(parents=True)
        if rise:
            self.source.write_text('unsafe fn f() {}\n#[cfg(feature="app-test")]\nfn draw() {}')
        card.write_text(json.dumps(dict(reason="legacy sink", unit="P1", counter="test_lines", amount=amount)))
        self.git("add", str(card))
        status = int(rise != amount)
        update = self.run_tool("update", "--clippy", self.report, status=status)
        self.commit()
        step = self.run_tool("step", "HEAD^", status=status)
        if status:
            for result in (update, step):
                self.assertIn(f"test_lines: allowance {amount} must match production rise {rise}", result.stderr)
        else:
            compared = self.run_tool("compare", "HEAD^", "HEAD", status=1)
            self.assertIn("test_lines 0 -> 2", compared.stderr)

    def test_test_lines_card_exact(self):
        self.check_test_lines_card(2, 2)

    def test_test_lines_card_too_large(self):
        self.check_test_lines_card(3, 2)

    def test_test_lines_card_too_small(self):
        self.check_test_lines_card(1, 2)

    def test_test_lines_card_without_growth(self):
        self.check_test_lines_card(1, 0)

    def test_test_lines_card_cannot_admit_unsafe_or_be_split(self):
        folder = self.root / ratchet.budget.ALLOWANCES
        folder.mkdir(parents=True)
        self.source.write_text('unsafe fn f() {}\n#[cfg(feature="app-test")]\nunsafe fn draw() {}')
        card = dict(reason="legacy sink", unit="P1", counter="test_lines", amount=2)
        (folder / "loan.json").write_text(json.dumps(card))
        self.git("add", str(folder))
        self.assertIn("new unsafe", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        for name in ("loan", "other"):
            (folder / (name + ".json")).write_text(json.dumps(dict(card, amount=1)))
        self.commit()
        failure = self.run_tool("step", "HEAD^", status=1)
        self.assertIn("test_lines: expected one allowance", failure.stderr)
        self.assertIn("new unsafe", failure.stderr)

    def check_blocks_card(self, amount, problem=None, *, host=False, extra="", last="3"):
        guard = "#[cfg(not(crust_shipping))] " if host else ""
        self.source.write_text(guard + "unsafe fn f() { unsafe { 1 } } unsafe fn g() {}")
        self.commit()
        card = self.root / ratchet.budget.ALLOWANCES / "blocks.json"
        card.parent.mkdir(parents=True)
        card.write_text(json.dumps(dict(reason="split", unit="Q4", counter="unsafe_blocks", amount=amount)))
        self.git("add", str(card))
        self.source.write_text("fn f() { unsafe { 1 } unsafe { 2 } unsafe { " + last + " } }" + extra)
        update = self.run_tool("update", "--clippy", self.report, status=int(bool(problem)))
        self.commit()
        step = self.run_tool("step", "HEAD^", status=int(bool(problem)))
        if problem:
            for result in (update, step):
                self.assertIn(problem, result.stderr)

    def test_blocks_card_exact(self):
        self.check_blocks_card(2)

    def test_blocks_card_too_large(self):
        self.check_blocks_card(3, "unsafe_blocks: allowance 3 must match production rise 2")

    def test_blocks_card_too_small(self):
        self.check_blocks_card(1, "unsafe_blocks: allowance 1 must match production rise 2")

    def test_blocks_card_unsafe_rises(self):
        self.check_blocks_card(2, "unsafe_blocks: production unsafe rises", extra=" unsafe fn g() {}")

    def test_blocks_card_shipping_rises(self):
        self.check_blocks_card(2, "unsafe_blocks: production unsafe_shipping rises", host=True)

    def test_blocks_card_cannot_admit_larger_blocks(self):
        self.check_blocks_card(2, "largest_block", last="f()")

    def test_real_test_lines_replace_shipping_alternative(self):
        self.source.write_text('#[cfg(any(feature="display-uc8253", feature="app-test"))]\nfn draw() {}')
        self.commit()
        self.run_tool("update", "--clippy", self.report)
        self.source.write_text('#[cfg(feature="app-test")]\nfn draw() {}')
        with self.subTest(gate="check"):
            self.assertIn("test_lines 0 -> 2", self.run_tool("check", status=1).stderr)
        self.commit()
        with self.subTest(gate="step"):
            self.assertIn("total test_lines 0 -> 2", self.run_tool("step", "HEAD^", status=1).stderr)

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
        self.assertEqual(data["after"]["production"]["total"]["test_lines"], 2)
        self.assertEqual(data["after"]["fixtures"]["total"]["test_lines"], 2)
        self.assertNotIn("unsafe", data["after"]["total"])
        self.assertFalse(self.lock.exists())

    unsafe = 'unsafe fn read() {}\n'
    export = '#[no_mangle] pub extern "C" fn callback() {}\n'

    def test_production_rise_and_fixture_rise(self):
        fixture = self.root / "test/probe.rs"
        fixture.write_text(self.reason)
        self.commit()
        fixture.write_text(self.reason + self.unsafe + self.export + "struct Row(fn(), *const u8);")
        self.commit()
        data = json.loads(self.run_tool("compare", "HEAD^", "HEAD", "--json").stdout)
        self.assertEqual(data["after"]["production"]["total"], data["before"]["production"]["total"])
        for field in ("unsafe", "exports", "fn_fields", "raw_fields"):
            self.assertEqual(data["fixture_changes"][field], 1)
        self.run_tool("update", "--clippy", self.report)
        self.run_tool("check")
        self.source.write_text(self.source.read_text() + self.unsafe)
        self.commit()
        result = self.run_tool("compare", "HEAD^", "HEAD", status=1)
        self.assertIn("lib.rs: unsafe 1 -> 2", result.stderr)

    def test_new_fixture_needs_a_reason_and_cannot_lose_it(self):
        path = self.root / "test/probe.rs"
        for text in (self.unsafe, self.export):
            path.write_text(text)
            self.assertIn("host-only fixture", self.run_tool("check", status=1).stderr)
            self.run_tool("update", "--clippy", self.report, status=1)
        path.write_text(self.reason + self.unsafe)
        self.run_tool("update", "--clippy", self.report)
        path.write_text("fn clean() {}")
        self.assertIn("lost its safety reason", self.run_tool("check", status=1).stderr)

    def test_font_encoder_is_host_only_unless_firmware_uses_it(self):
        self.check_host_generator("lib/EpdFont/scripts/train.rs")

    def test_theme_writer_is_host_only_unless_firmware_uses_it(self):
        self.check_host_generator("scripts/theme_view.rs")

    def check_host_generator(self, path):
        encoder = self.root / path
        encoder.parent.mkdir(parents=True, exist_ok=True)
        encoder.write_text("#![forbid(unsafe_code)]")
        self.git("add", path)
        self.commit()
        self.source.write_text(f'#[path = "../../../../{path}"] mod encoder;')
        self.commit()
        result = json.loads(self.run_tool("compare", "HEAD^", "HEAD", "--json").stdout)
        self.assertIn(path, result["before"]["fixtures"]["files"])
        self.assertIn(path, result["after"]["production"]["files"])
        encoder.with_name("other.rs").write_text("#![forbid(unsafe_code)]")
        self.assertIn(f"neither scope: {Path(path).with_name('other.rs')}", self.run_tool("check", status=1).stderr)

    def test_neither_scope_and_old_lock(self):
        extra = self.root / "other.rs"
        extra.write_text("#![forbid(unsafe_code)]")
        self.assertIn("neither scope: other.rs", self.run_tool("check", status=1).stderr)
        extra.unlink()
        self.lock.write_text('{"files": {}, "clippy": {}, "crates": {}}')
        for action in ("check", "update"):
            self.assertIn("expected idiom lock version 2", self.run_tool(action, status=1).stderr)
        self.commit()
        self.run_tool("compare", "HEAD^", "HEAD")

    def test_build_inputs_override_location_and_test_spelling(self):
        self.source.write_text("""
            #[cfg(test)] mod unit;
            #[cfg(feature = "app-test")] mod host;
            #[cfg(feature = "ui-oracle")] mod panel;
            #[cfg(any(test, feature = "ui-oracle"))] mod shared;
            #[cfg(not(target_os = "none"))] mod desktop;
            #[path = "../../../../test/driver.rs"] mod driver;
            #[cfg_attr(feature = "app-test", path = "fake.rs")] mod real;
            include!("../../../../test/fragment.rs");
        """)
        for module in ("unit", "host", "panel", "shared", "desktop", "fake", "real"):
            (self.source.parent / (module + ".rs")).write_text("#![forbid(unsafe_code)]")
        for name in ("driver", "fragment", "board", "ignored"):
            (self.root / ("test/" + name + ".rs")).write_text("#![forbid(unsafe_code)]")
        (self.root / "platformio.ini").write_text(
            "[env:x]\nextra_scripts = pre:scripts/build_rust.py\n"
            "build_src_filter = +<../test/*.rs> -<../test/ignored.rs>"
            " -<../test/driver.rs> -<../test/fragment.rs>\n")
        self.commit()
        data = json.loads(self.run_tool("compare", "HEAD", "HEAD", "--json").stdout)["after"]
        self.assertEqual({Path(k).stem for k in data["fixtures"]["files"]},
                         {"unit", "host", "desktop", "fake", "ignored"})
        self.assertEqual({Path(k).stem for k in data["production"]["files"]},
                         {"lib", "real", "shared", "panel", "board", "driver", "fragment"})
        # Compare reads both builds from Git. The checkout can disagree.
        (self.root / "scripts/build_rust.py").write_text('command += ["-p", "x"]\nfeatures = ["app-test"]')
        self.commit()
        (self.root / "scripts/build_rust.py").unlink()
        changed = json.loads(self.run_tool("compare", "HEAD^", "HEAD", "--json").stdout)
        self.assertIn("rust/crates/x/src/host.rs", changed["after"]["production"]["files"])
        self.assertIn("rust/crates/x/src/panel.rs", changed["after"]["fixtures"]["files"])

    def legacy(self):
        path = self.root / "test/legacy.rs"
        path.write_text(self.unsafe + self.export)
        lock = ratchet.read_lock(self.lock)
        lock["fixtures"]["files"]["test/legacy.rs"] = ratchet.scan(path.read_text())[0]
        lock["grandfathered"] = ["test/legacy.rs"]
        ratchet.write_lock(self.lock, lock)
        self.assertIn("after grandfathered fixtures 1", self.run_tool("check").stdout)
        return path

    def test_grandfathered_cannot_grow_or_transfer(self):
        path = self.legacy()
        original = self.lock.read_bytes()
        for extra in (self.unsafe, self.export):
            path.write_text(self.unsafe + self.export + extra)
            self.run_tool("update", "--clippy", self.report, status=1)
            self.assertEqual(original, self.lock.read_bytes())
        path.rename(path.with_name("renamed.rs"))
        self.run_tool("update", "--clippy", self.report, status=1)
        self.assertEqual(original, self.lock.read_bytes())

    def test_grandfathered_remove_on_deletion(self):
        self.legacy().unlink()
        self.run_tool("check", status=1)
        self.run_tool("update", "--clippy", self.report)
        self.assertEqual(ratchet.read_lock(self.lock)["grandfathered"], [])
        self.run_tool("check")

    def test_grandfathered_remove_on_reason(self):
        path = self.legacy()
        path.write_text(self.reason + path.read_text() + self.unsafe)
        self.run_tool("update", "--clippy", self.report)
        self.assertEqual(ratchet.read_lock(self.lock)["grandfathered"], [])
        path.write_text(self.unsafe)
        self.run_tool("update", "--clippy", self.report, status=1)

    def test_grandfathered_remove_on_last_use(self):
        path = self.legacy()
        path.write_text(self.export)
        self.run_tool("update", "--clippy", self.report)
        self.assertEqual(ratchet.read_lock(self.lock)["grandfathered"], ["test/legacy.rs"])
        path.write_text("")
        self.run_tool("update", "--clippy", self.report)
        self.assertIn("after grandfathered fixtures 0", self.run_tool("check").stdout)
        path.write_text(self.unsafe)
        self.run_tool("update", "--clippy", self.report, status=1)

    def test_non_unsafe_fields_and_grandfathered_changes_in_compare(self):
        path = self.legacy()
        self.commit()
        (self.root / "test/fields.rs").write_text("struct S(*mut u8, fn());")
        self.commit()
        result = self.run_tool("compare", "HEAD^", "HEAD")
        self.assertIn("fn_fields=+1", result.stdout)
        self.assertIn("raw_fields=+1", result.stdout)
        path.write_text(path.read_text() + self.export)
        self.commit()
        result = self.run_tool("compare", "HEAD^", "HEAD", status=1)
        self.assertIn("legacy.rs: add", result.stderr)
        path.write_text(self.reason + path.read_text())
        self.commit()
        data = json.loads(self.run_tool("compare", "HEAD~2", "HEAD", "--json").stdout)
        self.assertEqual(data["after"]["grandfathered_count"], 0)
        self.assertEqual(data["fixture_changes"]["exports"], 1)

    def test_forwarded_feature_and_mixed_module(self):
        manifest = self.source.parents[1] / "Cargo.toml"
        manifest.write_text(manifest.read_text() + """
            [features]
            ui-oracle = ["dep:driver", "driver/board"]
            [dependencies]
            driver = { path = "../driver", optional = true }
        """)
        driver = self.root / "rust/crates/driver"
        driver.mkdir()
        (driver / "Cargo.toml").write_text('[package]\nname="driver"\n[lib]\npath="entry.rs"')
        for module in ("entry", "firmware", "mixed", "off", "unit"):
            (driver / (module + ".rs")).write_text("#![forbid(unsafe_code)]")
        (driver / "entry.rs").write_text("""
            #[cfg(feature = "board")] mod firmware;
            #[cfg(not(feature = "board"))] mod off;
            #[cfg(test)] mod tests {
                #[path = "../mixed.rs"] mod share;
                mod unit;
            }
            mod mixed;
        """)
        (driver / "tests").mkdir()
        (driver / "unit.rs").rename(driver / "tests/unit.rs")
        self.commit()
        result = json.loads(self.run_tool("compare", "HEAD", "HEAD", "--json").stdout)
        self.assertEqual({Path(p).stem for p in result["after"]["production"]["files"]},
                         {"entry", "firmware", "lib", "mixed"})
        self.assertEqual({Path(p).stem for p in result["after"]["fixtures"]["files"]}, {"unit", "off"})

    def test_inner_condition_and_new_orphan(self):
        self.source.write_text("mod gated;")
        path = self.source.parent / "gated.rs"
        path.write_text("#![cfg(test)]\n" + self.unsafe)
        self.assertIn("host-only fixture", self.run_tool("check", status=1).stderr)
        path.write_text("#![cfg(test)]\n" + self.reason + self.unsafe)
        self.run_tool("update", "--clippy", self.report, status=1)
        path.write_text(self.reason + path.read_text())
        self.assertIn("new unsafe", self.run_tool("update", "--clippy", self.report, status=1).stderr)
        path.write_text("#![cfg(test)]\nfn safe() {}")
        self.run_tool("update", "--clippy", self.report)
        self.source.write_text("")
        self.assertIn("neither scope", self.run_tool("check", status=1).stderr)


if __name__ == "__main__":
    unittest.main()
