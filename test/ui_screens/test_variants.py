"""Exercise real Git restoration and image-store entries without firmware or emulation."""
import contextlib
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
import json
import os
from pathlib import Path
from types import SimpleNamespace
import subprocess
import tempfile
import unittest
from unittest.mock import patch

loader = SourceFileLoader("variants", str(Path(__file__).resolve().parent / "lane_kit/variants"))
variants = module_from_spec(spec_from_loader(loader.name, loader))
loader.exec_module(variants)


compile_image = variants.compile_image


class Variants(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.kit = root / "kit"
        self.kit.mkdir()
        repo = root / "tree"
        repo.mkdir()
        self.enterContext(contextlib.chdir(repo))
        self.enterContext(patch.object(variants, "KIT", self.kit))
        self.enterContext(patch.object(variants, "checked_map"))
        self.enterContext(patch.object(variants, "compile_image", side_effect=self.compile))
        self.args = SimpleNamespace(kind="loop", out=root / "out", put=True, store=root / "store",
                                    plain_sha256=None, expected_sha256=None, max_plain_misses=None)
        self.patch = self.kit / "clock/loopfixture.py"
        self.patch.parent.mkdir()
        self.patch.write_text("from pathlib import Path\nPath('source').write_text('patched')\n"
                              "Path('added by patch').write_text('temporary')\n")
        variants.git("init", "-q")
        Path("source").write_text("plain")
        Path(".gitignore").write_text(".pio/\nignored\n")
        variants.git("add", ".")
        self.commit()
        sdk = variants.git("rev-parse", "HEAD").strip().decode()
        variants.git("update-index", "--add", "--cacheinfo", f"160000,{sdk},freeink-sdk")
        self.commit()
        variants.git("clone", "-q", ".", "freeink-sdk")
        variants.git("-C", "freeink-sdk", "checkout", "-q", sdk)
        self.compile(self.args.out, "plain")
        self.plain = variants.inventory(variants.BUILD)
        self.args.plain_sha256 = self.plain["firmware.bin"]["sha256"]

    def commit(self):
        variants.git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                     "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")

    def compile(self, out, kind, limit=None):
        variants.BUILD.mkdir(parents=True, exist_ok=True)
        for name in variants.FILES:
            (variants.BUILD / name).write_text(kind + name)
        return {}

    def restored(self):
        self.assertEqual(variants.git("status", "--short"), b"")
        self.assertEqual(Path("source").read_text(), "plain")
        self.assertFalse(Path("added by patch").exists())
        self.assertEqual(variants.inventory(variants.BUILD), self.plain)

    def test_logical_directory_defeats_prefix_map(self):
        alias = self.kit / "alias"
        alias.symlink_to(Path.cwd(), target_is_directory=True)
        with patch.dict(os.environ, PWD=str(alias)):
            with self.assertRaisesRegex(ValueError, "ccache cannot share"):
                variants.build(self.args)
        with patch.dict(os.environ, PWD=str(Path.cwd())):
            variants.check_location()
        variants.compile_image.assert_not_called()
        self.restored()

    def test_dirty(self):
        Path("source").write_text("work in progress")
        with self.assertRaisesRegex(ValueError, "clean worktree"):
            variants.build(self.args)
        self.assertEqual(Path("source").read_text(), "work in progress")

    def test_untracked(self):
        Path("new").write_text("mine")
        with self.assertRaisesRegex(ValueError, "clean worktree"):
            variants.build(self.args)
        self.assertEqual(Path("new").read_text(), "mine")

    def test_failed_patch(self):
        with self.patch.open("a") as stream:
            stream.write("raise SystemExit(9)\n")
        with self.assertRaises(subprocess.CalledProcessError):
            variants.build(self.args)
        self.restored()

    def test_failed_build(self):
        Path("ignored").write_text("mine")
        # Exercise the actual cost wrapper and a failed child, without taking
        # a hardware build slot or invoking a compiler.
        fake = self.kit / "pio"
        fake.write_text('#!/bin/sh\n[ "$CRUST_CHECK_BUILD" = 1 ] || exit 42\n'
                        'echo partial >.pio/build/ui_oracle/firmware.bin\nexit 17\n')
        fake.chmod(0o755)
        self.enterContext(patch.dict(os.environ, PATH=str(self.kit) + os.pathsep + os.environ["PATH"]))
        self.enterContext(patch.object(variants, "heavy", return_value=contextlib.nullcontext(0)))
        variants.compile_image.side_effect = compile_image
        with self.assertRaisesRegex(ValueError, "loop build failed " + r"\(17\)"):
            variants.build(self.args)
        self.assertEqual(json.loads((self.args.out / "cost.jsonl").read_bytes())["exit_status"], 17)
        self.restored()
        self.assertEqual(Path("ignored").read_text(), "mine")

    def test_wrong_plain(self):
        self.args.plain_sha256 = "0" * 64
        with self.assertRaisesRegex(ValueError, "plain BIN mismatch"):
            variants.build(self.args)
        variants.compile_image.assert_not_called()
        self.restored()

    def test_build_plain_and_reject_wrong_variant(self):
        (variants.BUILD / "firmware.bin").unlink()
        self.args.expected_sha256 = "0" * 64
        with self.assertRaisesRegex(ValueError, "unexpected loop"):
            variants.build(self.args)
        self.assertEqual([c.args[1] for c in variants.compile_image.call_args_list], ["plain", "loop"])
        self.restored()

    def test_both_kinds_with_stored_plain(self):
        store = variants.gate_store.Store(self.args.store)
        key = variants.gate_store.image_key(variants.git("rev-parse", "HEAD").decode().strip(),
                                             "ui_oracle", True)
        variants.gate_store.put_image(store, key, variants.BUILD)
        self.args.plain_sha256 = None
        variants.build(self.args)
        self.args.kind = "sleep"
        (self.kit / "patch_sleep.py").write_bytes(self.patch.read_bytes())
        instrument = self.kit / "B/E/instrument.py"
        instrument.parent.mkdir(parents=True)
        instrument.write_text("# rust markers")
        variants.build(self.args)
        self.restored()
        manifest = json.loads((self.args.out / "MANIFEST.json").read_bytes())
        self.assertEqual(set(manifest["variants"]), {"loop", "sleep"})
        entries = list(self.args.store.glob("images/*/*"))
        self.assertEqual(len(entries), 3)
        entry, = (p for p in entries if variants.verified_entry(p)["key"].get("variant") == "sleep")
        args = SimpleNamespace(directory=self.args.out, parent=entry, kind="sleep")
        variants.check(args)
        instrument.write_text("# old kit")
        with self.assertRaisesRegex(ValueError, "script digest"):
            variants.check(args)

    def test_verified_parent(self):
        variants.build(self.args)
        self.restored()
        entry, = self.args.store.glob("images/*/*")
        args = SimpleNamespace(directory=self.args.out, parent=entry, kind=None)
        variants.check(args)
        args.kind = "sleep"
        with self.assertRaisesRegex(ValueError, "patch kind"):
            variants.check(args)
        args.kind = "loop"
        self.patch.write_text("different kit")
        with self.assertRaisesRegex(ValueError, "script digest"):
            variants.check(args)
        manifest = json.loads((self.args.out / "MANIFEST.json").read_text())
        self.assertIn(" M source", manifest["variants"]["loop"]["status"])
        (entry / "data/firmware.bin").write_bytes(b"bad")
        with self.assertRaisesRegex(ValueError, "invalid ui_oracle"):
            variants.check(args)
