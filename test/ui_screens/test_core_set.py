"""Host tests for the coverage core set: drift of the checked-in data, derivation and the unreached list."""
import base64
import copy
import io
import json
import os
import shutil
import subprocess
import tempfile
import unittest
import zlib
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

import core_set
import select_cases


SIZE = (core_set.FLASH_SIZE + core_set.IRAM_SIZE) // core_set.BLOCK


def mask(*addresses):
    data = bytearray(SIZE)
    for a in addresses:
        offset = a - core_set.FLASH if a >= core_set.FLASH else a - core_set.IRAM + core_set.FLASH_SIZE
        data[offset // 16] |= 1 << offset % 16 // 2
    return bytes(data)


def packed(data):
    return base64.b64encode(zlib.compress(data)).decode()


class CheckedInSet(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.core = json.loads(core_set.CORE.read_text())
        cls.index = select_cases.inventory()
        cls.suite = core_set.suite()

    def test_set_matches_the_current_matrix(self):
        """Drift test. After a matrix change run `core_set.py derive` again (README, Coverage core set)."""
        self.assertEqual(core_set.problems(self.core, self.index, declared=self.suite), [])

    def test_identity_and_size(self):
        for name in ('firmware.bin', 'firmware.elf'):
            self.assertRegex(self.core['image'][name], '^[0-9a-f]{64}$')
        self.assertRegex(self.core['revision'], '^[0-9a-f]{40}$')
        for key in ('release_version', 'cli_sha256', 'qemu_sha256', 'qemu_version'):
            self.assertTrue(self.core['emulator'][key])
        self.assertEqual(self.core['recorder_sha256'], core_set.capture.sha(core_set.PLUGIN))
        self.assertEqual(len(self.core['cases']), len(set(self.core['cases'])))
        self.assertTrue(set(self.core['unmeasured']) <= set(self.core['cases']))

    def problem(self, text, core=None, index=None, step=None, declared=None):
        found = core_set.problems(core or self.core, index or self.index, step, declared or self.suite)
        self.assertTrue(any(text in p for p in found), found)

    def test_age(self):
        step = self.core['step']
        for ok in (step, step + core_set.MAX_AGE):
            self.assertEqual(core_set.problems(self.core, self.index, ok, self.suite), [])
        self.problem(f'more than {core_set.MAX_AGE} steps', step=step + core_set.MAX_AGE + 1)
        self.problem('after step', step=step - 1)

    def test_changed_matrix_is_refused(self):
        changed = copy.deepcopy(self.suite)
        next(g for g in changed['groups'] if g['id'] == 'files')['screens'][0]['steps'] = ['press:up']
        self.problem('case matrix changed: files', declared=changed)
        # Only the wait before the first step depends on this mark, so old recordings stay valid.
        waits = copy.deepcopy(self.suite)
        for group in waits['groups']:
            if not group.pop('awake', False):
                group['awake'] = True
        self.assertEqual(core_set.problems(self.core, self.index, declared=waits), [])
        added = copy.deepcopy(self.suite)
        added['groups'].append(dict(added['groups'][0], id='new-screen'))
        index = dict(self.index, **{'new-screen': {'x3-o0-d0-new-screen', 'x4-o0-d0-new-screen'}})
        self.problem('case matrix changed: new-screen', index=index, declared=added)
        self.problem('groups without a case: x3/new-screen, x4/new-screen', index=index, declared=added)
        gone = dict(self.index)
        del gone['xtc']
        self.problem('undeclared cases', index=gone)

    def test_missing_group_on_one_board_is_refused(self):
        core = dict(self.core, cases=[n for n in self.core['cases'] if not n.startswith('x4') or '-xtc' not in n])
        self.problem('groups without a case: x4/xtc', core=core)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'core.json'
            path.write_text(json.dumps(core))
            with patch.object(core_set, 'CORE', path), self.assertRaisesRegex(ValueError, 'core set refused'):
                core_set.load(self.index, core['step'])


class Derivation(unittest.TestCase):
    # Three functions of 32 bytes. The last is in internal RAM.
    A, B, C = core_set.FLASH, core_set.FLASH + 0x20, core_set.IRAM
    TABLE = {A: (32, 'a'), B: (32, 'b'), C: (32, 'c')}

    def rows(self):
        A, B, C = self.A, self.B, self.C
        runs = {'x3-o0-d0-files': ([A, B], 5), 'x3-o0-d1-files': ([A], 1), 'x4-o0-d0-files': ([A], 2),
                'x4-o0-d1-files': ([A], 1), 'x3-o0-d0-xtc': ([A, C], 4), 'x3-o0-d1-xtc': ([A, A + 0x10], 9),
                'x4-o0-d0-xtc': ([A], 3), 'x4-o1-d0-files': ([A], 50), 'x4-o1-d1-files': ([A, B], 50)}
        return {name: dict(case=name, seconds=s, marks=packed(mask(*code))) for name, (code, s) in runs.items()}

    def test_three_properties(self):
        rows = self.rows()
        picked, functions, blocks = core_set.choose(rows, self.TABLE, {'files', 'xtc'})
        self.assertEqual((functions, blocks), (3, 4))
        self.assertEqual(len(picked), len(set(picked)))
        data = {n: core_set.marks(r) for n, r in rows.items()}
        executed = core_set.finder(self.TABLE)
        for address in self.TABLE:
            runs = lambda names: sum(address in executed(data[n]) for n in names)
            self.assertGreaterEqual(runs(picked), min(core_set.REPEATS, runs(rows)))
        self.assertEqual(set().union(*(core_set.blocks(data[n]) for n in picked)),
                         set().union(*map(core_set.blocks, data.values())))
        # One slow case is the only one with the second block of `a`. The last group and board pair is added at the end.
        self.assertIn('x3-o0-d1-xtc', picked)
        self.assertEqual({(n[:2], n[9:]) for n in picked}, {('x3', 'files'), ('x3', 'xtc'), ('x4', 'files'), ('x4', 'xtc')})
        self.assertNotIn('x4-o1-d0-files', picked)

    def test_function_bounds(self):
        reached = lambda *a: core_set.finder(self.TABLE)(mask(*a))
        self.assertEqual(reached(self.A + 30), {self.A})
        self.assertEqual(reached(self.B), {self.B})
        self.assertEqual(reached(self.B + 32), set())
        self.assertEqual(reached(self.C + 2), {self.C})

    def test_derive_keeps_changed_and_new_cases_and_rejects_another_image(self):
        index = {g: select_cases.inventory()[g] for g in ('clock', 'files', 'xtc')}
        digests = core_set.definitions(core_set.suite())
        names = [n for g in index for n in sorted(index[g])]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'firmware.bin').write_bytes(b'bin')
            (root / 'firmware.elf').write_bytes(b'elf')
            image = core_set.image(root)
            for n in names[1:]:
                group = core_set.split(n, digests)[3]
                (root / f'{n}.json').write_text(json.dumps(dict(
                    case=n, image=image, group='old' if group == 'files' else digests[group],
                    seconds=1, marks=packed(mask(self.A)))))
            (root / 'x3-o0-d0-retired.json').write_text(json.dumps(dict(
                case='x3-o0-d0-retired', image=image, group='x', seconds=1, marks=packed(mask(self.A)))))
            identity = root / 'identity'
            identity.write_text(json.dumps(dict(cli='/private/path', cli_sha256='1')))
            args = core_set.argparse.Namespace(records=[root], elf=root / 'firmware.elf', emulator_identity=identity,
                                               step=40, revision='r', out=root / 'core')
            with patch.object(core_set, 'functions', return_value=self.TABLE), \
                    patch.object(select_cases, 'inventory', return_value=index), redirect_stdout(io.StringIO()):
                core_set.derive(args)
            core = json.loads(args.out.read_text())
            self.assertEqual(set(core['unmeasured']), {names[0]} | index['files'])
            self.assertNotIn('x3-o0-d0-retired', core['cases'])
            self.assertEqual(core['emulator'], {'cli_sha256': '1'})
            self.assertEqual(core_set.problems(core, index, 48), [])
            args.out = root / 'core2'
            (root / 'firmware.elf').write_bytes(b'other')
            with self.assertRaisesRegex(ValueError, 'do not all belong to this image'):
                core_set.derive(args)
            self.assertFalse(args.out.exists())

    def test_plan_and_batches(self):
        index = select_cases.inventory()
        groups = core_set.matrix(index, core_set.suite())
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'plan'
            path.write_text('core shared inputs: ["f"]\n# note\n[guard] 2\ntimeout/x3-o0-d0-up\nx3-o0-d0-files-t2\n')
            self.assertEqual(core_set.planned(path, index), {'timeout/x3-o0-d0-up', 'x3-o0-d0-files-t2'})
            path.write_text('x3-o0-d0-typo\n')
            with self.assertRaisesRegex(ValueError, 'Undeclared cases'):
                core_set.planned(path, index)
        names = {n for g in groups for n in index[g]}
        shards = core_set.batches(names, groups, 8)
        self.assertEqual(sorted(n for s in shards for n in s), sorted(names))
        for shard in shards:
            self.assertEqual(len({core_set.split(n, groups)[:3] for n in shard}), 1)
            self.assertLessEqual(len(shard), 16)

    def test_empty_recording_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            marks = Path(tmp) / 'marks'
            for data in (b'', bytes(SIZE)):
                marks.write_bytes(data)
                with self.assertRaisesRegex(ValueError, 'Empty coverage'):
                    core_set.store(Path(tmp) / 'records', 'case', marks)


class Unreached(unittest.TestCase):
    def test_link_layout_is_not_a_change(self):
        data = lambda address: {0x3fca04c8: 'table+0', 0x3fcb04c8: 'table+0'}.get(address, 'DATA')
        far = [(0, 'lui a5,0x3fca0'), (4, 'addi a5,a5,1224'), (8, 'auipc ra,0x1'), (12, 'jalr 20(ra) # 1010 <g>'),
               (16, 'beqz a0,18 <f+0x18>'), (20, 'lw a1,12(a0)'), (24, 'ret')]
        near = [(100, 'lui a5,0x3fcb0'), (104, 'addi a5,a5,1224'), (108, 'jal 2000 <g>'),
                (110, 'beqz a0,112 <f+0x12>'), (112, 'lw a1,12(a0)'), (114, 'ret')]
        same = lambda lines: core_set.normalize('f', lines, data)
        near[3] = (110, 'beqz a0,72 <f+0xe>')  # 0x72 = 114, the last line
        self.assertEqual(same(far), same(near))
        field = [(a, s.replace('lw a1,12', 'lw a1,16')) for a, s in near]
        self.assertNotEqual(same(far), same(field))
        callee = [(a, s.replace('<g>', '<h>')) for a, s in near]
        self.assertNotEqual(same(far), same(callee))

    def test_names_need_a_reason_and_go_stale(self):
        changed = {'app::web::put', 'app::web::get', 'app::files::open', 'app::done'}
        missing, unnamed, stale = core_set.judge(changed, {'app::done'}, ['app::web::*', 'app::done'])
        self.assertEqual(missing, ['app::files::open', 'app::web::get', 'app::web::put'])
        self.assertEqual((unnamed, stale), (['app::files::open'], ['app::done']))
        name = '<[u8; 80: usize] as core::Index>::index'
        self.assertTrue(core_set.matches(name, name) and core_set.matches(name, '<[u8*::index'))
        self.assertFalse(core_set.matches(name, '*Index') or core_set.matches(name, '<[u8]*'))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'named'
            path.write_text('# comment\napp::web::*\tweb supplement\n')
            self.assertEqual(core_set.reasons(path), {'app::web::*': 'web supplement'})
            path.write_text('app::web::*\n')
            with self.assertRaisesRegex(ValueError, 'PATTERN<TAB>REASON'):
                core_set.reasons(path)

    @unittest.skipUnless(shutil.which('riscv32-esp-elf-gcc') or
                         (Path.home() / '.platformio/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-gcc').exists(),
                         'needs the RISC-V toolchain')
    def test_new_and_changed_functions_of_two_images(self):
        source = '''int kept(int a) { return a * 3; }
int changed(int a) { return a + STEP; }
#if STEP > 1
int added(int a) { return changed(a) ^ 5; }
#endif
int padding[STEP * 100]; int *look(int i) { return padding + i; }
void _start(void) {}'''
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'f.c').write_text(source)
            for name, step in (('old', 1), ('new', 2)):
                (root / name).mkdir()
                subprocess.run([core_set.tool('gcc'), '-march=rv32imc', '-mabi=ilp32', '-O1', '-fno-inline', '-nostdlib',
                                f'-DSTEP={step}', '-Wl,-Ttext=0x42000000', str(root / 'f.c'),
                                '-o', str(root / name / 'firmware.elf')], check=True)
                (root / name / 'firmware.bin').write_bytes(b'')
            elf = root / 'new/firmware.elf'
            address = {name: a for a, (_, name) in core_set.functions(elf).items()}

            def run(code, image='new', named=None):
                records = root / 'records'
                shutil.rmtree(records, ignore_errors=True)
                records.mkdir()
                (records / 'r.json').write_text(json.dumps(dict(
                    case='r', image=core_set.image(root / image), marks=packed(mask(*code)))))
                args = core_set.argparse.Namespace(parent=root / 'old/firmware.elf', candidate=elf, records=[records],
                                                   plan=None, named=named)
                with redirect_stdout(io.StringIO()) as out:
                    failed = core_set.unreached(args)
                return failed, out.getvalue()

            failed, text = run([address['kept']])
            self.assertTrue(failed)
            self.assertIn('[unnamed] 2\nadded\nchanged\n', text)
            self.assertFalse(run([address['added'], address['changed']])[0])
            failed, text = run([address['changed']])
            self.assertTrue(failed)
            self.assertIn('[unnamed] 1\nadded\n', text)
            named = root / 'named'
            named.write_text('added\tno caller yet\n')
            failed, text = run([address['changed']], named=named)
            self.assertFalse(failed)
            self.assertIn('[named] 1 added: no caller yet', text)
            self.assertTrue(run([address['added'], address['changed']], named=named)[0])
            with self.assertRaisesRegex(ValueError, 'No record belongs to the candidate'):
                run([address['kept']], image='old')


class Recorder(unittest.TestCase):
    def test_hook_marks_only_emulator_runs(self):
        original = subprocess.Popen
        try:
            runs = []
            core_set.hook('/p.so', runs)
            with tempfile.TemporaryDirectory() as tmp:
                emulator = Path(tmp) / 'eink-qemu'
                emulator.write_text('#!/bin/sh\nexit 0\n')
                os.chmod(emulator, 0o755)
                command = [str(emulator), 'run', tmp, '--out', tmp + '/case/run']
                subprocess.run(command, check=True)
                marks = Path(tmp).resolve() / 'case/run.coverage'
                self.assertEqual(command[-2:], ['--qemu-arg=-plugin', f'--qemu-arg=/p.so,out={marks}'])
                other = [str(emulator), 'sd', 'get']
                subprocess.run(other, check=True)
                self.assertEqual(len(other), 3)
                self.assertEqual(runs, [(Path(tmp).resolve(), marks)])
        finally:
            subprocess.Popen = original


if __name__ == '__main__':
    unittest.main()
