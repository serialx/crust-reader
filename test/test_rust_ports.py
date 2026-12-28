#!/usr/bin/env python3
"""Exercise the port gate using recorded GNU text, independent of host object format."""

import copy
from collections import defaultdict
import importlib.util
import re
import runpy
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from theme_ports import RELOAD, THEMES, last_slots, theme_matrix

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "ports", ROOT / "scripts/check_rust_ports.py"
)
ports = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ports)
FIXTURE = ROOT / "test/fixtures/rust_ports"


class HookEnvironment:
    def __init__(self, mode="enforce", profile="default", core_compile="Inactive", compare=False):
        self.mode, self.profile = mode, profile
        self.core_compile = core_compile
        self.variables = {"XP_SIMPLE_BAND_COMPARE": compare}
        self.dependencies, self.actions = [], []
        self.always, self.required, self.aliases = [], [], []

    def get(self, name, default):
        return self.variables.get(name, default)

    def subst(self, name):
        return {
            "$PIOENV": self.profile,
            "$ARDUINO_LIB_COMPILE_FLAG": self.core_compile,
            "$PROJECT_DIR": str(ROOT),
            "$PYTHONEXE": "python3",
            "$BUILD_DIR": "build",
        }[name]

    def GetProjectOption(self, name, default):
        return self.mode

    def PioPlatform(self):
        return self

    def get_package_dir(self, package):
        return "/tools"

    def Value(self, value):
        return ("SCons value", value)

    def Depends(self, target, dependencies):
        self.dependencies.extend(dependencies)

    def VerboseAction(self, action, description):
        return action

    def File(self, name):
        return self

    def children(self):
        return ["native.o", "libxp_ffi.a"]

    def Alias(self, name, sources=None, action=None):
        self.aliases.append((name, sources))
        if action:
            self.actions.append(action)
        return name

    def AlwaysBuild(self, node):
        self.always.append(node)

    def NoCache(self, node):
        self.uncached = node

    def Requires(self, program, check):
        self.required.append((program, check))


class HookReportTests(unittest.TestCase):
    """Run the CLI against recorded GNU output with small local tool stand-ins."""

    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name).resolve()
        self.build = self.root / "default"
        self.archive = self.build / "rust/c3/release/firmware/libxp_ffi.a"
        self.archive.parent.mkdir(parents=True)
        self.archive.write_bytes((FIXTURE / "rust.nm").read_bytes())
        self.map = self.build / "firmware.map"
        (self.build / "firmware.elf").write_bytes(b"stand-in")
        self.map.write_text("Linker script and memory map\n.flash.text 0x42000020 0x4\n"
                            " .text.OUTLINED_FUNCTION_0 0x42000022 0x2 default/rust/c3/release/firmware/libxp_ffi.a(rust.o)\n"
                            " .text.xp_call_memcpy 0x42000020 0x4 default/rust/c3/release/firmware/libxp_ffi.a(rust.o)\n"
                            "   0x42000020 xp_call_memcpy\n"
                            "   0x42000020 app_main\nLOAD default/native.o\n"
                            "LOAD default/rust/c3/release/firmware/libxp_ffi.a\n")
        self.obj = self.build / "native.o"
        self.obj.write_bytes(b"\x7fELF\x01\x01" + bytes(12) + b"\xf3\x00" + (FIXTURE / "native.readelf").read_bytes())
        for name in ("ports.h", "ports.lock", "policy.txt"):
            shutil.copyfile(FIXTURE / name, self.root / name)
        (self.root / "dynamic.lock").write_text("PORTS@ports.cpp.o bidi\nPORTS@ports.cpp.o panel\n")
        (self.root / "src").mkdir()
        (self.root / "src/test.cpp").write_text("int x;")
        for name, command in {
            "objdump": "echo ' 0 .flash.text 00000004 42000020'; echo '42000020 g F app_main'",
            "ar": "exit 1",
            "gcc": 'echo "$0"',
            "g++": 'cat ports.h',
            "nm": 'if [ "$2" = -P ]; then cat "$3"; fi',
            "readelf": 'tail -c +21 "$4" | sed "s|^File: |File: $(dirname "$4")/|"',
        }.items():
            tool = self.root / name
            tool.write_text("#!/bin/sh\n" + command + "\n")
            tool.chmod(0o755)
        self.run_ports("--build-hook")

    def run_ports(self, *options, reused=False, fail=False):
        result = subprocess.run(
            [sys.executable, ports.__file__, "--source", self.root, "--build-dir", self.build,
             "--tool-prefix", str(self.root) + "/", "--policy", "policy.txt", "--lock", "ports.lock",
             "--dynamic-lock", "dynamic.lock", *options],
            cwd=self.root, capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, int(fail), result.stdout + result.stderr)
        self.assertEqual("reused build hook" in result.stdout, reused, result.stdout)
        if not fail and not reused:
            self.assertIn("full check", result.stdout)
        return result.stdout

    def test_shadow_failure_is_not_a_gate_or_a_cache_hit(self):
        before = self.run_ports(reused=True)
        report = self.run_ports("--shadow", "shadow.json", "--shadow-image", "missing.elf")
        self.assertIn("shadow unresolved:", report)
        self.assertIn("[REPORT ONLY]", report)
        self.assertEqual(before.splitlines()[1:4], report.splitlines()[1:4])
        self.run_ports(reused=True)
        (self.root / "ports.lock").write_text("")
        self.run_ports("--shadow", "shadow.json", "--shadow-image", "missing.elf", fail=True)

    def test_preprocess_uses_device_diagnostic_layout(self):
        args = mock.Mock(source=ROOT, tool_prefix="")
        with mock.patch.object(ports.subprocess, "check_output", return_value="") as cpp:
            ports.preprocess(args, {"table": {}, "rustfill": {}})
        self.assertIn("-DARDUINO=1", cpp.call_args.args[0])

    def test_split_headers_are_scanned_and_unrelated_headers_excluded(self):
        for name in ("crust-firmware", "crust-sys", "crust-platform", "unrelated"):
            directory = self.root / "rust/crates" / name / "include"
            directory.mkdir(parents=True)
            (directory / "ports.h").touch()
        args = mock.Mock(source=self.root, tool_prefix="")
        with mock.patch.object(ports.subprocess, "check_output", return_value=""):
            headers, _ = ports.preprocess(args, {"table": {}, "rustfill": {}})
        self.assertEqual(headers, {f"rust/crates/{name}/include/ports.h"
                                   for name in ("crust-firmware", "crust-sys", "crust-platform")})

    def test_debug_log_imports_follow_flags(self):
        policy = self.root / "policy.txt"
        initial = policy.read_text()
        name = "xp_native_bidi_acquire"
        policy.write_text(initial.replace("import " + name, "import " + name + " debug-log"))
        level = self.build / "rust/xp-log-level"
        self.run_ports(fail=True)  # Missing evidence is not a release profile.
        level.write_text("2\n")
        self.run_ports("--build-hook")
        self.run_ports(reused=True)
        for value in ("1", "0", "off", "invalid"):
            level.write_text(value)
            self.run_ports(fail=True)
        self.archive.write_text(self.archive.read_text().replace(name + " U\n", ""))
        level.write_text("2")
        self.assertIn("stale direct import", self.run_ports(fail=True))
        for value in ("1", "0", "off"):
            level.write_text(value)
            self.run_ports()
        policy.write_text(initial)
        self.assertIn("stale direct import", self.run_ports(fail=True))

    def test_match_reuses_only_successful_hook(self):
        self.run_ports(reused=True)
        self.run_ports("--build-hook")
        self.run_ports("--report")
        self.run_ports("--ssd1677-resident")
        for option in ("--write-lock", "--write-dynamic-lock", "--json"):
            self.run_ports(option, option[2:])
            self.assertTrue((self.root / option[2:]).is_file())
        self.run_ports(reused=True)
        (self.build / ".rust-ports-report").write_text("truncated")
        self.run_ports()
        self.run_ports()  # A standalone command never publishes a hook report.

    def test_input_changes_invalidate_even_with_preserved_timestamp(self):
        for path in (self.obj, self.archive, self.root / "src/test.cpp", self.root / "ports.h",
                     self.root / "readelf", self.root / "policy.txt", self.root / "dynamic.lock"):
            with self.subTest(path=path):
                original = path.read_bytes()
                stat = path.stat()
                # Keep the fixture valid while changing bytes.
                if path == self.obj:
                    path.write_bytes(original[:8] + b"X" + original[9:])
                else:
                    path.write_bytes(original + b"\n")
                os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns))
                self.run_ports()
                path.write_bytes(original)
        self.run_ports(reused=True)
        self.build = self.build.rename(self.root / "other")
        self.map = self.build / "firmware.map"
        self.map.write_text(self.map.read_text().replace("default/", "other/"))
        self.run_ports()

    def test_stale_objects_are_ignored_until_linked(self):
        stale = self.build / "removed.o"
        stale.write_bytes(b"bad object")
        self.run_ports(reused=True)
        self.run_ports("--build-hook")
        self.map.write_text(self.map.read_text() + "LOAD default/removed.o\n")
        self.run_ports(fail=True)
        stale.unlink()
        self.run_ports(fail=True)
        self.map.write_text(self.map.read_text().replace("0x4\n", "0x8\n"))
        self.assertIn("does not match", self.run_ports("--report", fail=True))

    def test_stale_edge_and_missing_input_cannot_pass(self):
        lock = self.root / "ports.lock"
        original = lock.read_bytes()
        lock.write_bytes(original + b"Reader.bidi gone\n")
        self.assertIn("stale Reader.bidi -> gone", self.run_ports(fail=True))
        lock.write_bytes(original)
        self.archive.unlink()
        self.run_ports(fail=True)


class PortTests(unittest.TestCase):
    def setUp(self):
        self.native = (FIXTURE / "native.readelf").read_text()
        self.rust = ports.rust_symbols((FIXTURE / "rust.nm").read_text())
        self.config = ports.policy(FIXTURE / "policy.txt")
        self.headers = {"ports.h": (FIXTURE / "ports.h").read_text()}
        self.lock = {
            tuple(line.split())
            for line in (FIXTURE / "ports.lock").read_text().splitlines()
        }

    def run_check(self):
        paths, _, errors = ports.analyse(
            ports.objects(self.native.splitlines()),
            self.rust,
            self.config,
            self.headers,
        )
        differences, summary = ports.compare(paths, self.lock, self.config)
        return errors + differences, summary

    def route_fixture(self, plant):
        # The linked transcript includes Rust instructions. The original
        # checker consumes the corresponding archive symbols, not the code.
        nm = (FIXTURE / "rust.nm").read_text() + "xp_run T 40 10\n"
        header = self.headers["ports.h"].replace(
            "  void (*panel)", "  void (*left)(void);\n  void (*right)(void);\n  void (*panel)"
        )
        for field in ("left", "right"):
            self.config["inherited"]["Reader." + field] = ["R1"]
            self.lock.add(("Reader." + field, "xp_bidi_reorder"))
        middle = ["xp_keyboard_metrics", "bidi_wrapper"]
        if plant == "swap":
            middle.reverse()
        targets = ["xp_keyboard_metrics", *middle, "panel"]
        symbols = {"xp_keyboard_metrics": 2, "panel": 3, "bidi_wrapper": 5}
        records = "\n".join(
            f"{4 * i:08x} {symbols[name]:06x}01 R_RISCV_32 00000000 {name} + 0"
            for i, name in enumerate(targets)
        )
        text = (self.native.replace("8 OBJECT", "16 OBJECT")
                .replace("000008 00 A", "000010 00 A")
                .replace("contains 5 entries:", "contains 6 entries:")
                .replace("0x100 contains 2 entries:", "0x100 contains 4 entries:")
                .replace("UND xp_panel", "UND xp_panel\n  5: 00000000 0 NOTYPE GLOBAL DEFAULT UND bidi_wrapper")
                .replace("00000000 00000201 R_RISCV_32 00000000 xp_keyboard_metrics + 0\n"
                         "00000004 00000301 R_RISCV_32 00000000 panel + 0", records))
        code = "42000040:\t8082\tret\n"
        if plant == "extern":
            code = "42000040:\t0c0000ef\tjal\t42000100 <xp_keyboard_metrics>\n"
        if plant == "alias":
            nm += "xp_reorder_alias T 0 10\n"
            text = text.replace("xp_bidi_reorder", "xp_reorder_alias")
        if plant == "return":
            header += "\ntypedef void (*Finish)(void);\nFinish xp_native_bidi_acquire(const void *state);\n"
            code = ("42000040:\t0d0000ef\tjal\t42000110 <xp_native_bidi_acquire>\n"
                    "42000044:\t842a\tmv\ts0,a0\n42000046:\t9402\tjalr\ts0\n"
                    "42000110:\t4108\tlw\ta0,0(a0)\n42000112:\t8082\tret\n")
        return ports.objects(text.splitlines()), ports.rust_symbols(nm), {"ports.h": header}, code

    def test_legacy_route_controls(self):
        baseline = None
        transcript = []
        for plant in ("clean", "extern", "swap", "alias", "return"):
            native, rust, headers, _ = self.route_fixture(plant)
            paths, _, errors = ports.analyse(native, rust, self.config, headers)
            slots, _ = ports.dynamic_inventory(native, rust[0], self.config, headers)
            if baseline is None:
                baseline = slots
            errors += ports.compare_dynamic(slots, baseline)
            errors += ports.compare(paths, self.lock, self.config)[0]
            transcript.append((plant, [e.splitlines()[0] for e in errors]))
        self.assertEqual(transcript, [
            ("clean", []), ("extern", []), ("swap", []),
            ("alias", [f"new {r} -> xp_reorder_alias" for r in
                       ("Reader.bidi", "Reader.left", "Reader.right", "xp_keyboard_metrics")]
             + [f"stale {r} -> xp_bidi_reorder: regenerate the lock after reviewing the removed path" for r in
                ("Reader.bidi", "Reader.left", "Reader.right", "xp_keyboard_metrics")]),
            ("return", []),
        ])

    def shadow_fixture(self, plant="clean", cfg="feature=small", signature="()", body="body"):
        native, rust, headers, code = self.route_fixture(plant)
        addresses = {"xp_bidi_reorder": 0x42000000, "xp_panel": 0x42000030,
                     "xp_run": 0x42000040, "xp_keyboard_metrics": 0x42000100,
                     "xp_native_bidi_acquire": 0x42000110, "bidi_wrapper": 0x42000120,
                     "panel": 0x42000130}
        functions = {addr: dict(name=name, rust=name in rust[0], text=body if name == "xp_run" else name,
                                types=[signature], size=16) for name, addr in addresses.items()}
        if "xp_reorder_alias" in rust[0]:
            functions[0x42000000]["name"] += "|xp_reorder_alias"
        records = native[3]["ports.cpp.o", ".rodata.PORTS"]
        targets = [name[1].removeprefix(".text.") if isinstance(name, tuple) else name
                   for _, name, _ in sorted(records)]
        raw = b"".join(addresses[name].to_bytes(4, "little") for name in targets)
        code += ("42000100:\t020000ef\tjal\t42000120 <bidi_wrapper>\n"
                 "42000120:\tee1ff0ef\tjal\t42000000 <xp_bidi_reorder>\n"
                 "42000130:\tf01ff0ef\tjal\t42000030 <xp_panel>\n")
        edges, unresolved = ports.shadow_transfers(code.splitlines(), functions)
        tables = ports.shadow_tables(self.config, headers, set(), {"PORTS": [(0, len(raw))]},
                                     lambda a, n: raw[a:a+n], functions, unresolved)
        return ports.shadow_routes(functions, edges, tables, unresolved, self.lock, {"cfg": cfg})

    def test_shadow_rust_owner_uses_input_extent(self):
        text = (" .text.unlikely\n"
                "  0x42000000 0x40 dir/libxp_ffi.a(rust.o)\n"
                " .text.xp_native 0x42000040 0x20 native.o\n")
        sizes = {0x42000000: 12, 0x42000020: 32, 0x42000040: 32}
        self.assertEqual(ports.shadow_rust_functions(text, sizes), {0x42000000, 0x42000020})

    def test_shadow_paths(self):
        before = self.shadow_fixture()
        self.assertEqual(ports.shadow_findings(before, before), [])
        external = self.shadow_fixture("extern")
        self.assertEqual(ports.shadow_findings(external, before), [
            "unheld reentry: xp_run -> xp_keyboard_metrics -> bidi_wrapper -> xp_bidi_reorder"
        ])
        self.assertTrue(external["routes"][0]["pair_held"])
        # A complete dispatch vector changes the context of even the two
        # unchanged end fields. The middle destinations are still identical.
        self.assertEqual(ports.shadow_findings(self.shadow_fixture("swap"), before), [
            "unheld slot: Reader.bidi -> xp_keyboard_metrics -> bidi_wrapper -> xp_bidi_reorder",
            "unheld slot: Reader.left -> bidi_wrapper -> xp_bidi_reorder",
            "unheld slot: Reader.right -> xp_keyboard_metrics -> bidi_wrapper -> xp_bidi_reorder",
            "unheld slot: Reader.panel -> panel -> xp_panel",
        ])
        alias = ports.shadow_findings(self.shadow_fixture("alias"), before)
        self.assertEqual(alias[:4], [
            "unheld slot: Reader.bidi -> xp_keyboard_metrics -> bidi_wrapper -> xp_bidi_reorder|xp_reorder_alias",
            "unheld slot: Reader.left -> xp_keyboard_metrics -> bidi_wrapper -> xp_bidi_reorder|xp_reorder_alias",
            "unheld slot: Reader.right -> bidi_wrapper -> xp_bidi_reorder|xp_reorder_alias",
            "unresolved alias identity: xp_bidi_reorder|xp_reorder_alias -> 0x42000000",
        ])
        self.assertEqual(ports.shadow_findings(self.shadow_fixture("return"), before), [
            "unheld import: xp_run -> xp_native_bidi_acquire",
            "unresolved indirect: xp_run -> possible result of xp_native_bidi_acquire at 0x42000040 via s0"
            " -> 0x42000046 jalr s0",
        ])

    def test_shadow_saved_result_survives_other_call_but_not_overwrite(self):
        functions = {pc: dict(size=16, name=name) for pc, name in
                     ((0x100, "caller"), (0x200, "produce"), (0x300, "other"))}
        code = ["100:\t100000ef\tjal\t200 <produce>", "104:\t842a\tmv\ts0,a0",
                "106:\t1fa000ef\tjal\t300 <other>", "10a:\t9402\tjalr\ts0"]
        _, pending = ports.shadow_transfers(code, functions)
        self.assertEqual(pending[0]["path"], [
            "caller", "possible result of produce at 0x100 via s0", "0x10a jalr s0"
        ])
        code.insert(-1, "10a:\t4401\tli\ts0,0")
        code[-1] = "10c:\t9402\tjalr\ts0"
        _, pending = ports.shadow_transfers(code, functions)
        self.assertEqual(pending[0]["path"], ["caller", "0x10c jalr s0"])

    def test_shadow_context_is_part_of_identity(self):
        def key(**options):
            return self.shadow_fixture("extern", **options)["routes"][0]["identity"]
        self.assertEqual(len({key(), key(cfg="feature=large"), key(signature="(u32)"), key(body="edited")}), 4)

    def test_only_reader_sampler_accesses_raw_status_facts(self):
        # The field captures layout only. Method calls such as self.status_facts(...)
        # dispatch through the sampler and must remain distinct from field access.
        source = ROOT / "rust/crates/xp-ffi/src"
        field = re.compile(r"\.\s*status_facts\b(?!\s*\()")
        users = [
            path.relative_to(source).as_posix()
            for path in source.rglob("*.rs")
            if field.search(path.read_text())
        ]
        self.assertEqual(users, ["app/epub/readings.rs"])

    def test_rust_slot_requires_the_named_target(self):
        native = ports.objects(self.native.splitlines())
        self.config["rustslot"]["Scene.paint"] = ["xp_bidi_reorder"]
        slots, _ = ports.dynamic_inventory(native, self.rust[0], self.config, self.headers)
        self.assertIn(("Scene.paint", "xp_bidi_reorder"), slots)
        self.config["rustslot"]["Scene.paint"] = ["xp_.*"]
        with self.assertRaisesRegex(ValueError, "one exact Rust export"):
            ports.dynamic_inventory(native, self.rust[0], self.config, self.headers)

    def test_physical_allowed(self):
        errors, summary = self.run_check()
        self.assertEqual(errors, [])
        self.assertIn("'physical': 1", summary)
        self.assertIn("common path clean: no", summary)

    def test_new_pair_fails(self):
        self.lock.remove(("Reader.bidi", "xp_bidi_reorder"))
        self.assertTrue(any("new Reader.bidi" in e for e in self.run_check()[0]))

    def test_stale_lock_fails(self):
        self.lock.add(("Reader.bidi", "removed_export"))
        self.assertTrue(
            any("stale Reader.bidi -> removed_export" in e for e in self.run_check()[0])
        )

    def test_comparison_policy_extends_release_without_duplicates(self):
        directory = ports.HERE / "rust_ports"
        release = ports.policy(directory / "policy.txt", features=("ssd1677-resident",))
        # Files still filters and sorts names when the reader uses buffered end pages.
        ports.comparison_policy(
            directory / "fbf-compare.policy",
            release,
            {
                "xp_book_show_hidden",
                "xp_book_less",
                "xp_native_viewer_labels",
                "xp_native_prepared_open",
                "xp_native_screen_mark",
                "xp_native_screen_keep",
            },
            set(),
        )

    def test_comparison_locks_only_add_new_entries(self):
        directory = ports.HERE / "rust_ports"
        for release, extra in [
            ("ports.lock", "fbf-compare.lock"),
            ("dynamic.lock", "fbf-compare.dynamic.lock"),
        ]:
            with self.subTest(lock=extra):
                original = set((directory / release).read_text().splitlines())
                additions = set((directory / extra).read_text().splitlines())
                self.assertEqual(original & additions, set())

    def test_buffered_theme_keeps_pairs_retired_from_release(self):
        directory = ports.HERE / "rust_ports"
        config = ports.policy(directory / "fbf-compare.policy", comparison=True)
        pairs = {tuple(row.split()) for row in (directory / "fbf-compare.lock").read_text().splitlines()}
        # PN1 removed these from the ordinary build. Buffered hints still use them.
        self.assertIn(("xp_settings_shell_theme_reload", "xp_native_width"), config["owned"])
        self.assertLessEqual(config["owned"].keys(), pairs)

    def test_release_only_import_must_be_absent_from_comparison_archive(self):
        directory = ports.HERE / "rust_ports"
        release = ports.policy(directory / "policy.txt")
        with self.assertRaisesRegex(ValueError, "release-only imports present"):
            ports.comparison_policy(
                directory / "fbf-compare.policy", release, {"xp_native_splash_publish"}, set()
            )

    def absent_slot(self, row, exports):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "compare.policy"
            path.write_text(f"release-rustslot {row} # compiled out\n")
            config = defaultdict(dict)
            config["rustslot"] = {"Test.Source.replay": ["xp_test_replay"], "Other.Source.replay": ["xp_other"]}
            ports.comparison_policy(path, config, set(), exports)
            return config["rustslot"]

    def test_absent_rust_slot_leaves_only_its_own_contract(self):
        self.assertEqual(
            self.absent_slot("Test.Source.replay xp_test_replay", {"xp_other"}),
            {"Other.Source.replay": ["xp_other"]},
        )

    def test_rust_slot_named_absent_but_present_fails(self):
        with self.assertRaisesRegex(ValueError, "release-only Rust slot present"):
            self.absent_slot("Test.Source.replay xp_test_replay", {"xp_test_replay", "xp_other"})

    def test_absent_rust_slot_must_name_a_release_slot_and_its_target(self):
        for row in ("New.Source.replay xp_test_replay", "Test.Source.replay xp_wrong"):
            with self.subTest(row=row), self.assertRaisesRegex(ValueError, "unknown release-only Rust slot"):
                self.absent_slot(row, set())

    def test_comparison_exclusions_are_not_release_policy(self):
        for entry in ("release-only xp_test", "release-slot _ZTV4Test 2", "release-rustslot Test.replay xp_test"):
            with self.subTest(entry=entry), tempfile.TemporaryDirectory() as directory:
                path = Path(directory) / "policy.txt"
                path.write_text(f"{entry} # diagnostic only\n")
                with self.assertRaisesRegex(ValueError, "unknown or duplicate policy entry"):
                    ports.policy(path)

    def test_comparison_still_requires_other_release_pairs(self):
        excluded = ("xp_native_screen_keep", "target")
        required = ("another_import", "target")
        release = {excluded, required}
        lock = ports.comparison_lock(release, set(), {excluded[0]})
        errors, _ = ports.compare({}, lock, defaultdict(dict), release)
        self.assertEqual(
            errors,
            ["stale another_import -> target: regenerate the lock after reviewing the removed path"],
        )

    def test_unknown_release_slot_fails(self):
        with self.assertRaisesRegex(ValueError, "unknown release-only slots"):
            ports.comparison_dynamic_lock({("_ZTV4Test", "2")}, set(), {("_ZTV4Test", "3")})

    def test_duplicate_release_slot_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "compare.policy"
            path.write_text("release-slot _ZTV4Test 2 # compiled out\n" * 2)
            with self.assertRaisesRegex(ValueError, "duplicate policy entry"):
                ports.policy(path, comparison=True)

    def test_returning_release_slot_fails(self):
        slots = {("_ZTV4Test", "2")}
        with self.assertRaisesRegex(ValueError, "release-only slots present"):
            ports.comparison_dynamic_lock(slots, slots, slots)

    def test_comparison_still_requires_other_release_slots(self):
        excluded = ("_ZTV4Test", "2")
        required = ("_ZTV4Test", "3")
        lock = ports.comparison_dynamic_lock({excluded, required}, set(), {excluded})
        self.assertEqual(
            ports.compare_dynamic(set(), lock),
            ["stale dynamic slot _ZTV4Test 3: review removal and regenerate"],
        )

    def test_comparison_lock_refresh_cannot_defer_a_new_target(self):
        root = "Legacy.create"
        old = (root, "existing")
        new = (root, "introduced")
        paths = {old: ["factory", "existing"], new: ["factory", "introduced"]}
        config = defaultdict(dict)
        config["deferred"][root] = ["R7"]
        refreshed = set(paths)
        errors, _ = ports.compare(paths, refreshed, config, {old})
        self.assertEqual(
            errors, ["Legacy.create -> introduced: comparison-only re-entry needs an exact owner"]
        )
        config["owned"][new] = ["font_runtime"]
        errors, summary = ports.compare(paths, refreshed, config, {old})
        self.assertEqual(errors, [])
        self.assertIn("'owned': 1", summary)
        self.assertIn("'deferred': 1", summary)

    def test_every_comparison_root_needs_its_own_exact_destination(self):
        config = ports.policy(ports.HERE / "rust_ports/fbf-compare.policy", comparison=True)
        pairs = config["owned"].keys()
        paths = {pair: list(pair) for pair in pairs}
        for root in sorted({root for root, _ in pairs}):
            with self.subTest(root=root):
                changed = paths | {(root, "unreviewed"): [root, "unreviewed"]}
                errors, _ = ports.compare(changed, set(changed), config, set())
                self.assertEqual(
                    errors, [f"{root} -> unreviewed: comparison-only re-entry needs an exact owner"]
                )

    def test_missing_comparison_endpoint_retires_its_contract(self):
        config = ports.policy(ports.HERE / "rust_ports/fbf-compare.policy", comparison=True)
        paths = {pair: list(pair) for pair in config["owned"]}
        retired = ("xp_native_simple_chrome", "xp_sd_font_prewarm")
        del paths[retired]
        errors, _ = ports.compare(paths, set(paths), config, set())
        self.assertEqual(
            errors, ["xp_native_simple_chrome -> xp_sd_font_prewarm: stale exact owner"]
        )

    def test_table_size_mismatch_fails(self):
        self.native = self.native.replace("8 OBJECT", "12 OBJECT")
        with self.assertRaisesRegex(ValueError, "table size/slot/relocation mismatch"):
            self.run_check()

    def test_reserved_slot_has_no_relocation_or_target(self):
        self.config["reserved"]["Reader.panel"] = []
        with self.assertRaisesRegex(ValueError, "table size/slot/relocation mismatch"):
            self.run_check()
        self.native = self.native.replace("00000004 00000301 R_RISCV_32 00000000 panel + 0", "")
        paths, groups, errors = ports.analyse(
            ports.objects(self.native.splitlines()), self.rust, self.config, self.headers
        )
        self.assertFalse(errors)
        self.assertEqual(groups["Reader"], {"Reader.bidi"})
        self.assertNotIn(("Reader.panel", "xp_panel"), paths)
        self.config["patch"]["Reader.panel"] = ["panel"]
        with self.assertRaisesRegex(ValueError, "cannot have a target"):
            self.run_check()

    def test_unknown_reserved_slot_fails(self):
        self.config["reserved"]["Reader.absent"] = []
        with self.assertRaisesRegex(ValueError, "stale reserved slots"):
            self.run_check()

    def test_missing_and_duplicate_relocations_fail(self):
        original = self.native
        for replacement in ["", "00000000 00000301 R_RISCV_32 00000000 panel + 0"]:
            self.native = original.replace(
                "00000004 00000301 R_RISCV_32 00000000 panel + 0", replacement
            )
            with self.assertRaisesRegex(
                ValueError, "table size/slot/relocation mismatch"
            ):
                self.run_check()

    def test_r1_bidi_workspace_regression(self):
        self.native = self.native.replace(
            "00000000 00000313 R_RISCV_CALL_PLT 00000000 xp_bidi_reorder + 0",
            "00000000 00000313 R_RISCV_CALL_PLT 00000000 xp_bidi_reorder + 0\n00000004 00000413 R_RISCV_CALL_PLT 00000000 xp_bidi_workspace_size + 0\n00000008 00000513 R_RISCV_CALL_PLT 00000000 xp_bidi_workspace_align + 0",
        )
        self.native = self.native.replace(
            "File: ports.cpp.o",
            "  4: 00000000 0 NOTYPE GLOBAL DEFAULT UND xp_bidi_workspace_size\n"
            "  5: 00000000 0 NOTYPE GLOBAL DEFAULT UND xp_bidi_workspace_align\n"
            "File: ports.cpp.o",
        )
        errors, _ = self.run_check()
        for name in ["xp_bidi_workspace_size", "xp_bidi_workspace_align"]:
            for root in ["Reader.bidi", "xp_keyboard_metrics"]:
                self.assertTrue(
                    any(
                        "new " + root + " -> " + name in e and ".text.bidi_wrapper" in e
                        for e in errors
                    )
                )

    def test_physical_reuse_by_new_caller_fails(self):
        self.native = self.native.replace(
            "00000000 00000201 R_RISCV_32 00000000 xp_keyboard_metrics + 0",
            "00000000 00000301 R_RISCV_32 00000000 panel + 0",
        )
        self.assertTrue(
            any("new Reader.bidi -> xp_panel" in e for e in self.run_check()[0])
        )

    def test_layout_relocation_is_irrelevant(self):
        self.native = self.native.replace("000034", "000084").replace(
            "offset 0x100", "offset 0x900"
        )
        self.assertEqual(self.run_check()[0], [])

    def test_deferred_owners(self):
        for owner in [
            "R5", "R6", "R7", "NONREADER", "RUNTIME-SHOT", "RUNTIME-SLEEP", "SET-OWN", "THEME-CHROME"
        ]:
            config = copy.deepcopy(self.config)
            config["deferred"] = {r: [owner] for r in config["inherited"]}
            config["inherited"] = {}
            self.config = config
            errors, summary = self.run_check()
            self.assertEqual(errors, [])
            self.assertIn("common path clean: yes", summary)
            # Ownership is not permission to grow the pair lock.
            self.lock.remove(("Reader.bidi", "xp_bidi_reorder"))
            self.assertTrue(any("new Reader.bidi" in e for e in self.run_check()[0]))
            self.setUp()

    def test_unknown_owner_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "policy.txt"
            path.write_text("deferred Reader.bidi R99 # Unknown task.\n")
            with self.assertRaisesRegex(ValueError, "unknown owner"):
                ports.policy(path)

    def test_hex_symbol_size(self):
        self.native = self.native.replace("8 OBJECT", "0x8 OBJECT")
        self.assertEqual(self.run_check()[0], [])

    def test_missing_symbol_metadata_fails(self):
        self.native = self.native.replace(
            "00000313 R_RISCV_CALL_PLT", "00009913 R_RISCV_CALL_PLT"
        )
        with self.assertRaisesRegex(ValueError, "missing relocation symbol"):
            self.run_check()

    def test_slot_uses_symbol_index_not_duplicate_local_name(self):
        self.native = self.native.replace(
            "Relocation section '.rela.rodata.PORTS'",
            "  [ 3] .text.unrelated PROGBITS 00000000 000054 000010 00 AX 0 0 4\n"
            "Relocation section '.rela.rodata.PORTS'",
        ).replace(
            "File: KeyboardEntryActivity.cpp.o",
            "  5: 00000000 16 FUNC LOCAL DEFAULT 3 panel\n"
            "File: KeyboardEntryActivity.cpp.o",
        )
        self.assertEqual(self.run_check()[0], [])

    def test_rust_definition_is_not_hidden_by_a_native_weak_body(self):
        exports, imports = self.rust
        self.rust = (exports | {"bidi_wrapper"}, imports - {"bidi_wrapper"})
        self.native = self.native.replace(
            "16 FUNC GLOBAL DEFAULT 2 bidi_wrapper",
            "16 FUNC WEAK DEFAULT 2 bidi_wrapper",
        )
        self.native = self.native.replace(
            "Relocation section '.rela.text.bidi_wrapper'",
            "Relocation section '.rela.text.xp_native_bidi_acquire' at offset 0x100 contains 1 entry:\n"
            "00000000 00000213 R_RISCV_CALL_PLT 00000000 bidi_wrapper + 0\n"
            "Relocation section '.rela.text.bidi_wrapper'",
        )
        errors, _ = self.run_check()
        self.assertTrue(
            any("new xp_native_bidi_acquire -> bidi_wrapper" in e for e in errors)
        )
        self.assertTrue(any("new Reader.bidi -> bidi_wrapper" in e for e in errors))

    def test_hook_arguments_failure_and_mode_dependency(self):
        for mode in ["report", "enforce"]:
            env = HookEnvironment(mode)
            runpy.run_path(
                str(ROOT / "scripts/check_rust_ports_build.py"),
                init_globals={"env": env, "Import": lambda name: None},
            )
            self.assertIn(env.Value(mode), env.dependencies)
            self.assertEqual(len(env.actions), 1)
            self.assertEqual(env.always, ["check_rust_ports"])
            self.assertIn(("checkprogsize", "check_rust_ports"), env.required)
            self.assertIn(("check_rust_ports", "firmware_map"), env.aliases)
            self.assertIn(("buildprog", "check_rust_ports"), env.aliases)
            with mock.patch("subprocess.call", return_value=1) as call:
                self.assertEqual(env.actions[0]([], [], env), 1)
            command = call.call_args.args[0]
            self.assertTrue(all(isinstance(part, str) for part in command), command)
            self.assertIn("--build-hook", command)
            self.assertEqual("--report" in command, mode == "report")

    def test_ssd1677_import_follows_the_linked_feature(self):
        contract = ROOT / "scripts/rust_ports/policy.txt"
        root = "xp_native_x4_resident_bands"
        self.assertNotIn(root, ports.policy(contract)["import"])
        self.assertIn(root, ports.policy(contract, features=("ssd1677-resident",))["import"])
        for enabled in (False, True):
            env = HookEnvironment()
            env.variables["XP_SSD1677_RESIDENT"] = enabled
            runpy.run_path(str(ROOT / "scripts/check_rust_ports_build.py"),
                           init_globals={"env": env, "Import": lambda name: None})
            with mock.patch("subprocess.call", return_value=0) as call:
                env.actions[0]([], [], env)
            self.assertEqual("--ssd1677-resident" in call.call_args.args[0], enabled)

    def test_diagnostic_hook_checks_the_additional_contracts(self):
        env = HookEnvironment(profile="fbf3_compare", compare=True)
        runpy.run_path(
            str(ROOT / "scripts/check_rust_ports_build.py"),
            init_globals={"env": env, "Import": lambda name: None},
        )
        for name in ("fbf-compare.policy", "fbf-compare.lock"):
            self.assertIn(str(ROOT / "scripts/rust_ports" / name), env.dependencies)
        with mock.patch("subprocess.call", return_value=1) as call:
            self.assertEqual(env.actions[0]([], [], env), 1)
        self.assertIn("--fbf-compare", call.call_args.args[0])

    def test_hook_skips_other_boards(self):
        env = HookEnvironment(profile="x4pro")
        runpy.run_path(
            str(ROOT / "scripts/check_rust_ports_build.py"),
            init_globals={"env": env, "Import": lambda name: None},
        )
        self.assertEqual(env.actions, [])

    def test_hook_skips_core_only_build(self):
        env = HookEnvironment(core_compile="Build")
        runpy.run_path(
            str(ROOT / "scripts/check_rust_ports_build.py"),
            init_globals={"env": env, "Import": lambda name: None},
        )
        self.assertEqual(env.actions, [])

    def test_patched_framework_member_must_match_the_linked_archive(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            native = root / "patched/HWCDC.cpp.o"
            native.parent.mkdir()
            native.write_bytes(b"linked")
            text = ("libFrameworkArduino.a(HWCDC.cpp.o)\nLinker script and memory map\n"
                    "LOAD libFrameworkArduino.a\nLOAD rust/c3/release/firmware/libxp_ffi.a\n")
            with mock.patch.object(subprocess, "check_output", return_value=b"linked"):
                self.assertEqual(ports.object_files(root, root, text, "")[0], [native])
                native.write_bytes(b"stale")
                with self.assertRaisesRegex(ValueError, "HWCDC"):
                    ports.object_files(root, root, text, "")

    def test_native_directory_named_rust_is_not_cargo(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            native, cargo = root / "src/rust/port.cpp.o", root / "rust/ffi.rcgu.o"
            for path in [native, cargo]:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            text = ("Linker script and memory map\nLOAD src/rust/port.cpp.o\n"
                    "LOAD rust/ffi.rcgu.o\nLOAD rust/c3/release/firmware/libxp_ffi.a\n")
            self.assertEqual(ports.object_files(root, root, text, "")[0], [native])

    def test_weak_fallback_requires_a_native_definition(self):
        nm = "libxp_ffi.a[compiler_builtins-abc.rcgu.o]:\nmemcpy W 0 10\nnovel W 0 10\n"
        nm += "libxp_ffi.a[ffi.rcgu.o]:\napplication W 0 10\n"
        defined, _ = ports.rust_symbols(nm, {"memcpy", "application"})
        self.assertEqual(defined, {"novel", "application"})

    def test_callback_slot_requires_policy(self):
        self.headers["ports.h"] = self.headers["ports.h"].replace(
            "(*panel)(void)", "(*panel)(void (*sink)(void))"
        )
        self.assertTrue(any("callback-taking slot" in e for e in self.run_check()[0]))
        self.config["callback"]["Reader.panel"] = []
        self.assertEqual(self.run_check()[0], [])

    def test_unknown_static_table_is_walked(self):
        self.native = self.native.replace(
            ".text.bidi_wrapper", ".rodata.unknown_callbacks"
        ).replace(
            "16 FUNC GLOBAL DEFAULT 2 bidi_wrapper",
            "16 OBJECT GLOBAL DEFAULT 2 bidi_wrapper",
        )
        self.lock.remove(("Reader.bidi", "xp_bidi_reorder"))
        self.assertTrue(
            any(
                "new Reader.bidi" in e and ".rodata.unknown_callbacks" in e
                for e in self.run_check()[0]
            )
        )

    def test_dispatch_makes_clean_root_dirty(self):
        self.config["dispatch"]["stored"] = ["xp_native_bidi_acquire", "bidi_wrapper"]
        errors, _ = self.run_check()
        self.assertTrue(
            any("new xp_native_bidi_acquire -> xp_bidi_reorder" in e for e in errors)
        )

    def theme_graph(self):
        # Two slots share an endpoint, one only via policy dispatch. Reload
        # also reaches a third endpoint without touching the vtable.
        native = ports.objects(self.native.splitlines())
        graph, definitions, symbols, tables, _, _ = native
        root = ("theme.o", ".text.reload")
        table = ("theme.o", ".rodata.theme")
        name = THEMES[0]
        definitions[RELOAD].add(root)
        definitions[name].add(table)
        graph[root] = {name, "xp_bidi_workspace_size"}
        symbols[("theme.o", name)] = (table, 8, 28)
        tables[table] = [
            (28, "xp_keyboard_metrics", "R_RISCV_32"),
            (32, "xp_native_bidi_acquire", "R_RISCV_32"),
        ]
        graph[table] = {target for _, target, _ in tables[table]}
        self.config["dispatch"]["stored"] = ["xp_native_bidi_acquire", "bidi_wrapper"]
        self.config["dispatch"]["panel"] = ["xp_native_bidi_acquire", "panel"]
        _, _, errors = ports.analyse(native, self.rust, self.config, self.headers)
        self.assertEqual(errors, [])
        return native, self.rust[0], {(name, 5), (name, 6)}, {
            "xp_bidi_reorder", "xp_panel", "xp_bidi_workspace_size"
        }

    def test_theme_slots_keep_overlapping_paths_and_direct_reload(self):
        rows, other = theme_matrix(*self.theme_graph())
        self.assertEqual(rows, {
            (THEMES[0], 5): {"xp_bidi_reorder"},
            (THEMES[0], 6): {"xp_bidi_reorder", "xp_panel"},
        })
        self.assertEqual(other, {"xp_bidi_workspace_size"})
        self.assertEqual(last_slots(rows, other), {
            "xp_bidi_reorder": 5, "xp_panel": 6, "xp_bidi_workspace_size": "outside"
        })

    def test_direct_path_prevents_retiring_shared_endpoint(self):
        native, exports, slots, expected = self.theme_graph()
        graph, definitions, *_ = native
        for node in definitions[RELOAD]:
            graph[node].add("xp_keyboard_metrics")
        rows, other = theme_matrix(native, exports, slots, expected)
        self.assertEqual(last_slots(rows, other)["xp_bidi_reorder"], "outside")

    def test_missing_theme_slot_fails_even_when_union_is_unchanged(self):
        native, exports, slots, expected = self.theme_graph()
        graph, _, _, tables, _, _ = native
        table = ("theme.o", ".rodata.theme")
        _, target, _ = tables[table].pop(0)
        graph[table].remove(target)
        with self.assertRaisesRegex(ValueError, "missing theme slots.*BaseTheme.*5"):
            theme_matrix(native, exports, slots, expected)

    def test_theme_union_rejects_extra_endpoint(self):
        native, exports, slots, expected = self.theme_graph()
        graph, definitions, *_ = native
        for node in definitions["bidi_wrapper"]:
            graph[node].add("xp_bidi_workspace_align")
        with self.assertRaisesRegex(ValueError, "extra .*xp_bidi_workspace_align"):
            theme_matrix(native, exports, slots, expected)

    def test_theme_union_rejects_missing_direct_path(self):
        native, exports, slots, expected = self.theme_graph()
        graph, definitions, *_ = native
        for node in definitions[RELOAD]:
            graph[node].remove("xp_bidi_workspace_size")
        with self.assertRaisesRegex(ValueError, "missing .*xp_bidi_workspace_size"):
            theme_matrix(native, exports, slots, expected)

    def test_detached_theme_table_cannot_supply_missing_paths(self):
        native, exports, slots, expected = self.theme_graph()
        graph, definitions, *_ = native
        for node in definitions[RELOAD]:
            graph[node].remove(THEMES[0])
        with self.assertRaisesRegex(ValueError, "unreachable theme table"):
            theme_matrix(native, exports, slots, expected)

    def test_cold_theme_slot_fails_even_when_union_is_unchanged(self):
        native, exports, slots, expected = self.theme_graph()
        graph, definitions, *_ = native
        for node in definitions["xp_keyboard_metrics"]:
            graph[node].clear()
        with self.assertRaisesRegex(ValueError, "cold theme slot.*BaseTheme.*5"):
            theme_matrix(native, exports, slots, expected)

    def test_dispatch_selects_one_table_slot(self):
        self.config["dispatch"]["virtual"] = [
            "xp_native_bidi_acquire",
            "PORTS",
            "panel",
        ]
        errors, _ = self.run_check()
        self.assertTrue(
            any("new xp_native_bidi_acquire -> xp_panel" in e for e in errors)
        )
        self.assertFalse(
            any("new xp_native_bidi_acquire -> xp_bidi_reorder" in e for e in errors)
        )
        self.config["dispatch"]["virtual"][2] = "missing_method"
        with self.assertRaisesRegex(ValueError, "no named method"):
            self.run_check()

    def test_rust_filled_table(self):
        self.headers["ports.h"] += (
            "\ntypedef struct { void (*action)(void); } Filled;\n"
        )
        self.config["rustfill"]["Filled.action"] = ["xp_native_bidi_acquire", "ports.h"]
        errors, _ = self.run_check()
        self.assertTrue(
            any("new xp_native_bidi_acquire -> Filled.action" in e for e in errors)
        )
        self.config["rustfill"]["Filled.missing"] = self.config["rustfill"].pop(
            "Filled.action"
        )
        with self.assertRaisesRegex(ValueError, "missing header field"):
            self.run_check()

    def test_dynamic_new_vtable_and_slot_fail(self):
        old, _ = ports.dynamic_inventory(
            ports.objects(self.native.splitlines()), self.rust[0]
        )
        changed = self.native.replace("PORTS", "_ZTVNew")
        new, counts = ports.dynamic_inventory(
            ports.objects(changed.splitlines()), self.rust[0]
        )
        self.assertEqual(counts["hot_vtables"], 1)
        self.assertTrue(
            any(
                "new dynamic slot _ZTVNew" in e for e in ports.compare_dynamic(new, old)
            )
        )
        changed = (
            self.native.replace("8 OBJECT", "12 OBJECT")
            .replace("000008 00 A", "00000c 00 A")
            .replace(
                "00000004 00000301 R_RISCV_32 00000000 panel + 0",
                "00000004 00000301 R_RISCV_32 00000000 panel + 0\n00000008 00000301 R_RISCV_32 00000000 panel + 0",
            )
        )
        new, _ = ports.dynamic_inventory(
            ports.objects(changed.splitlines()), self.rust[0]
        )
        self.assertTrue(
            any(
                "new dynamic slot PORTS@ports.cpp.o 2" in e
                for e in ports.compare_dynamic(new, old)
            )
        )

    def test_stale_dynamic_lock_fails(self):
        old, _ = ports.dynamic_inventory(
            ports.objects(self.native.splitlines()), self.rust[0]
        )
        self.assertTrue(
            all(
                e.startswith("stale dynamic slot")
                for e in ports.compare_dynamic(set(), old)
            )
        )
        self.assertTrue(old)

    def test_new_direct_callback_import_requires_contract(self):
        self.native += "\nFile: relay.cpp.o\n  [ 1] .text.reader_relay PROGBITS 00000000 000034 000010 00 AX 0 0 4\n  1: 00000000 16 FUNC GLOBAL DEFAULT 1 reader_relay\n"
        self.rust[1].add("reader_relay")
        self.headers["ports.h"] += "\nvoid reader_relay(void (*sink)(void));\n"
        errors, _ = self.run_check()
        self.assertTrue(any("reader_relay: new direct import" in e for e in errors))
        self.config["import"]["reader_relay"] = []
        self.assertTrue(
            any(
                "reader_relay: direct import with callback" in e
                for e in self.run_check()[0]
            )
        )
        self.config["callback"]["reader_relay"] = []
        self.assertEqual(self.run_check()[0], [])

    def test_nested_callback_struct_parameter(self):
        self.headers["ports.h"] += (
            "\ntypedef struct { void (*sink)(void); } Callbacks;\n"
        )
        self.headers["ports.h"] = self.headers["ports.h"].replace(
            "(*panel)(void)", "(*panel)(const Callbacks* callbacks)"
        )
        self.assertTrue(
            any("Reader.panel: callback-taking" in e for e in self.run_check()[0])
        )

    def test_runtime_patch_is_explicit_and_checked(self):
        self.native = self.native.replace(
            "00000004 00000301 R_RISCV_32 00000000 panel + 0", ""
        )
        with self.assertRaisesRegex(ValueError, "relocation mismatch"):
            self.run_check()
        self.config["patch"]["Reader.panel"] = ["panel"]
        self.assertEqual(self.run_check()[0], [])

    def test_dynamic_lock_ignores_internal_function_rename(self):
        old, _ = ports.dynamic_inventory(
            ports.objects(self.native.splitlines()), self.rust[0]
        )
        changed = self.native.replace("bidi_wrapper", "renamed_wrapper")
        new, _ = ports.dynamic_inventory(
            ports.objects(changed.splitlines()), self.rust[0]
        )
        self.assertEqual(new, old)

    def test_named_table_middle_retirement_only_removes_retired_field(self):
        def inventory(names, targets):
            header = (
                "typedef struct { "
                + " ".join(f"void (*{name})(void);" for name in names)
                + " } Ports;"
            )
            records = "\n".join(
                f"{index * 4:08x} {symbols[target]:06x}01 R_RISCV_32 00000000 {target} + 0"
                for index, target in enumerate(targets)
            )
            native = (
                self.native.replace("8 OBJECT", f"{len(names) * 4} OBJECT")
                .replace("000008 00 A", f"{len(names) * 4:06x} 00 A")
                .replace("contains 5 entries:", "contains 6 entries:")
                .replace(
                    "at offset 0x100 contains 2 entries:",
                    f"at offset 0x100 contains {len(names)} entries:",
                )
                .replace(
                    "  4: 00000000 0 NOTYPE GLOBAL DEFAULT UND xp_panel",
                    "  4: 00000000 0 NOTYPE GLOBAL DEFAULT UND xp_panel\n"
                    "  5: 00000000 0 NOTYPE GLOBAL DEFAULT UND xp_native_bidi_acquire",
                )
                .replace(
                    "00000000 00000201 R_RISCV_32 00000000 xp_keyboard_metrics + 0\n"
                    "00000004 00000301 R_RISCV_32 00000000 panel + 0",
                    records,
                )
            )
            return ports.dynamic_inventory(
                ports.objects(native.splitlines()),
                self.rust[0],
                self.config,
                {"ports.h": header},
            )[0]

        symbols = {"xp_keyboard_metrics": 2, "panel": 3, "xp_native_bidi_acquire": 5}
        old = inventory(
            ["bidi", "retired", "idle", "panel"],
            ["xp_keyboard_metrics", "panel", "xp_native_bidi_acquire", "panel"],
        )
        new = inventory(
            ["bidi", "idle", "panel"],
            ["xp_keyboard_metrics", "xp_native_bidi_acquire", "panel"],
        )
        self.assertEqual(new - old, set())
        self.assertEqual(old - new, {("PORTS@ports.cpp.o", "retired")})
        self.assertEqual(len(ports.compare_dynamic(new, old)), 1)

    def test_rust_filled_retirement_preserves_remaining_field_names(self):
        self.headers["ports.h"] += (
            "\ntypedef struct { void (*first)(void); void (*retired)(void); "
            "void (*last)(void); } Filled;\n"
        )
        for name in ("first", "retired", "last"):
            self.config["rustfill"][f"Filled.{name}"] = [
                "xp_native_bidi_acquire",
                "ports.h",
            ]
        native = ports.objects(self.native.splitlines())
        old, _ = ports.dynamic_inventory(
            native, self.rust[0], self.config, self.headers
        )
        del self.config["rustfill"]["Filled.retired"]
        self.headers["ports.h"] = self.headers["ports.h"].replace(
            "void (*retired)(void);", ""
        )
        new, _ = ports.dynamic_inventory(
            native, self.rust[0], self.config, self.headers
        )
        self.assertEqual(new - old, set())
        self.assertEqual(old - new, {("Filled", "retired")})

    def test_release_fat_object_rejects_new_rust_call(self):
        # Keep the native relocation and add GCC's options section.
        with tempfile.TemporaryDirectory() as directory:
            obj = Path(directory) / "RustBidi.cpp.o"
            opts = b"'-flto=8' '-ffat-lto-objects'\0"
            obj.write_bytes(opts)
            self.native = self.native.replace(
                "File: RustBidi.cpp.o",
                f"File: {obj}\n  [ 3] .gnu.lto_.opts PROGBITS 00000000 000000 {len(opts):06x} 00 E 0 0 1",
            )
            self.assertEqual(self.run_check()[0], [])
            self.native = self.native.replace("xp_bidi_reorder", "xp_bidi_workspace_size")
            self.assertTrue(any("new Reader.bidi -> xp_bidi_workspace_size" in e for e in self.run_check()[0]))
            obj.write_bytes(b"'-flto=8' '-fno-fat-lto-objects'\0")
            with self.assertRaisesRegex(ValueError, "native LTO"):
                self.run_check()

    def test_native_lto_rejected(self):
        self.native = self.native.replace(
            ".text.bidi_wrapper PROGBITS", ".gnu.lto_bidi PROGBITS"
        )
        with self.assertRaisesRegex(ValueError, "native LTO"):
            self.run_check()

    def test_distinct_file_local_tables_do_not_share_identity(self):
        old, _ = ports.dynamic_inventory(
            ports.objects(self.native.splitlines()), self.rust[0]
        )
        changed = self.native + self.native.replace("ports.cpp.o", "other.cpp.o")
        new, _ = ports.dynamic_inventory(
            ports.objects(changed.splitlines()), self.rust[0]
        )
        self.assertTrue(
            any("new dynamic slot" in e for e in ports.compare_dynamic(new, old))
        )

    def test_library_path_normalization_cannot_merge_local_tables(self):
        changed = self.native.replace("ports.cpp.o", "libaa/Book/ports.cpp.o")
        changed += self.native.replace("ports.cpp.o", "libbb/Book/ports.cpp.o")
        with self.assertRaisesRegex(ValueError, "ambiguous local table identity"):
            ports.dynamic_inventory(ports.objects(changed.splitlines()), self.rust[0])


if __name__ == "__main__":
    unittest.main()
