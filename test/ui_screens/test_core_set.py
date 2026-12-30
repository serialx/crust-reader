"""Host tests for the coverage core set: drift of the checked-in data, derivation and the unreached list."""
import base64
import copy
import csv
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
from unittest.mock import call, patch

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

    def test_rel9_gap_table_names_real_x3_cases(self):
        with core_set.CORE.with_name('unreached.tsv').open() as source:
            rows = list(csv.DictReader(source, delimiter='\t'))
        self.assertEqual([int(row['REL9 ID']) for row in rows], list(range(1, 309)))
        inventory = set().union(*self.index.values())
        for row in rows:
            with self.subTest(function=row['Function']):
                kind = row['Class']
                self.assertIn(kind, ('A', 'B', 'C', 'D'))
                self.assertTrue(row['Trigger or constraint'])
                self.assertEqual(bool(row['Host test for B']), kind == 'B')
                size = row['Proposed removal review, default bytes']
                self.assertEqual(int(size or 0) > 0, kind == 'D')
                evidence = row['New X3 evidence or disposition']
                self.assertTrue(evidence)
                if evidence.startswith('x3-'):
                    self.assertIn(kind, ('A', 'B'))
                    for case in evidence.split(', '):
                        self.assertTrue(case.startswith('x3-'))
                        self.assertIn(case, inventory)
                        self.assertNotIn(case, self.core['unmeasured'])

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
        def without_xtc(machine):
            missing = core_set.on(self.index['xtc'], [machine])
            return dict(self.core, cases=[n for n in self.core['cases'] if n not in missing])

        core = without_xtc('x4')
        self.problem('groups without a case: x4/xtc', core=core)
        # An X3 step does not need the X4 case, but it needs its own.
        self.assertEqual(core_set.problems(core, self.index, machines=['x3']), [])
        less = without_xtc('x3')
        self.assertIn('groups without a case: x3/xtc', core_set.problems(less, self.index, machines=['x3'])[0])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'core.json'
            with patch.object(core_set, 'CORE', path):
                path.write_text(json.dumps(core))
                core_set.load(self.index, core['step'], ['x3'])
                with self.assertRaisesRegex(ValueError, 'core set refused'):
                    core_set.load(self.index, core['step'])
                path.write_text(json.dumps(less))
                with self.assertRaisesRegex(ValueError, 'core set refused.*x3/xtc'):
                    core_set.load(self.index, core['step'], ['x3'])

    def test_set_of_an_x3_recording_is_complete_for_x3(self):
        core = dict(self.core, cases=sorted(core_set.on(self.core['cases'], ['x3'])))
        self.assertEqual(core_set.problems(core, self.index, machines=['x3']), [])
        self.problem('groups without a case: x4/', core=core)


class LaneSet(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lanes = json.loads(core_set.LANES.read_text())
        cls.index = select_cases.inventory()

    def test_set_matches_the_current_families(self):
        """Drift test. After a change of a family run `core_set.py derive-lanes` again (README, Lane cases)."""
        self.assertEqual(core_set.lane_problems(self.lanes, self.index), [])
        self.assertEqual(sum(self.lanes['cases'].values()), self.lanes['functions'])
        for family, count in self.lanes['recorded'].items():
            self.assertLessEqual(count, len(self.index[family]))

    def test_changed_families_and_age_are_refused(self):
        step = self.lanes['step']
        self.assertEqual(core_set.lane_problems(self.lanes, self.index, step + core_set.MAX_AGE), [])
        # The highest-gain case can belong to an X3-only family.
        family = next(f for f in self.lanes['recorded'] if core_set.on(self.index[f], ['x4']))
        name = next(n for n in self.lanes['cases'] if n.startswith(family))
        fewer = dict(self.index, **{family: self.index[family] - {name}})
        rest = {n: g for n, g in self.lanes['cases'].items() if not n.startswith(family)}
        for text, lanes, index, at in [
                ('more than 8 steps', self.lanes, self.index, step + core_set.MAX_AGE + 1),
                ('after step', self.lanes, self.index, step - 1),
                (f'families changed: {family}', self.lanes, fewer, step),
                (f'undeclared cases: {name}', self.lanes, fewer, step),
                ('families changed: new/', self.lanes, dict(self.index, **{'new/': {'new/x3'}}), step),
                (f'without a case: {family}', dict(self.lanes, cases=rest), self.index, step)]:
            for machines in (['x3'], ['x3', 'x4']):
                found = core_set.lane_problems(lanes, index, at, machines)
                self.assertTrue(any(text in p for p in found), (text, found))
        # An X4 case does not stand for the family in an X3 plan.
        other = dict(self.lanes, cases={**rest, next(n for n in sorted(self.index[family]) if '/x4-' in n): 1})
        self.assertEqual(core_set.lane_problems(other, self.index, step), [])
        self.assertIn(f'without a case: {family}', core_set.lane_problems(other, self.index, step, ['x3'])[0])

    def test_derive_adds_what_the_matrix_does_not_execute(self):
        A, B, C = core_set.FLASH, core_set.FLASH + 0x20, core_set.IRAM
        # The second image has the same functions in another order and one that the first image lacks.
        tables = {b'ui': {A: (32, 'a'), B: (32, 'b'), C: (32, 'c')}, b'clock': {A: (32, 'c'), B: (32, 'a'), C: (32, 'd')}}
        index = {'files': {'x3-o0-d0-files'}, 'clock/': {'clock/x3-one', 'clock/x3-two'}, 'web/': {'web/x3-one', 'web/x3-two'}}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in tables:
                (root / name.decode()).mkdir()
                (root / name.decode() / 'firmware.elf').write_bytes(name)
                (root / name.decode() / 'firmware.bin').write_bytes(name)

            def write(case, image, *code):
                (root / (case.replace('/', '+') + '.json')).write_text(json.dumps(dict(
                    case=case, image=core_set.image(root / image), marks=packed(mask(*code)))))
            write('x3-o0-d0-files', 'ui', A)
            write('web/x3-one+0', 'ui', A)
            write('web/x3-one+1', 'ui', B)
            write('web/x3-two+0', 'ui', B, C)
            write('clock/x3-one+0', 'clock', A, C)
            write('clock/x3-two+0', 'clock', B)
            args = core_set.argparse.Namespace(records=[root], elf=[root / 'ui/firmware.elf', root / 'clock/firmware.elf'],
                                               step=40, revision='r', out=root / 'lanes')

            def derive():
                with patch.object(core_set, 'functions', side_effect=lambda elf: tables[elf.read_bytes()]), \
                        patch.object(select_cases, 'inventory', return_value=index), redirect_stdout(io.StringIO()):
                    core_set.derive_lanes(args)
            # `web/x3-two` reaches both functions. Each recorded family still keeps one case.
            derive()
            self.assertEqual(json.loads(args.out.read_text())['cases'], {'web/x3-two': 2, 'clock/x3-one': 0})
            write('web/x3-two+0', 'ui', B)
            derive()
            lanes = json.loads(args.out.read_text())
            self.assertEqual((lanes['cases'], lanes['functions']), ({'clock/x3-one': 1, 'web/x3-one': 1}, 2))
            self.assertEqual(lanes['recorded'], {'clock/': 2, 'web/': 2})
            # X4 alone would do with one case here. An X3 plan still gets all that X3 reaches.
            index['web/'].add('web/x4-all')
            write('web/x4-all+0', 'ui', B, C)
            derive()
            self.assertEqual(json.loads(args.out.read_text())['cases'], {'clock/x3-one': 1, 'web/x3-one': 1})
            write('web/x3-three+0', 'ui', B)
            with self.assertRaisesRegex(ValueError, 'Undeclared case: web/x3-three'):
                derive()
            args.elf.pop()
            with self.assertRaisesRegex(ValueError, 'No --elf for the image of clock/x3-one'):
                derive()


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
        # X3 comes first and reaches the same goals without X4.
        x3 = [n for n in picked if n.startswith('x3')]
        self.assertEqual(picked[:len(x3)], x3)
        self.assertEqual(set(x3), set(core_set.choose({n: r for n, r in rows.items() if n in core_set.on(rows, ['x3'])},
                                                      self.TABLE, {'files', 'xtc'})[0]))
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

    def test_exercise_rows_in_a_stock_plan(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'plan'
            index = select_cases.inventory()
            names = ['x3-o0-d0-files-t2', 'exercise/x3-epub-png-cover']
            path.write_text('\n'.join(names))
            self.assertEqual(core_set.planned(path, index), set(names))
            path.write_text('exercise/x3-unknown\n')
            with self.assertRaisesRegex(ValueError, 'Undeclared cases.*exercise/x3-unknown'):
                core_set.planned(path, index)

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

    def test_before_keeps_missed_copies_and_unmapped_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            elf = root / 'firmware.elf'
            elf.write_bytes(b'parent')
            row = dict(case='files', image={'firmware.elf': core_set.capture.sha(elf)}, marks=packed(mask(self.A)))
            (root / 'case.json').write_text(json.dumps(row))
            ranges = [(self.A, self.A + 2, 'f.c', 2), (self.B, self.B + 2, 'f.c', 3)]
            args = core_set.argparse.Namespace(elf=elf, records=[root], lines=['f.c:2-4', 'absent.rs:9'],
                                               file=None, diff=None, require=True, named=None)
            table = {self.A: (32, 'same'), self.B: (32, 'same')}
            with patch.object(core_set, 'functions', return_value=table), \
                    patch.object(core_set, 'line_ranges', return_value=ranges), \
                    patch.object(core_set, 'tool', return_value='cat'), redirect_stdout(io.StringIO()) as out:
                self.assertTrue(core_set.before(args))
                self.assertEqual(out.getvalue().splitlines()[1:], [
                    f'{self.A:#x}\tsame\tf.c\t2\tfiles', f'{self.B:#x}\tsame\tf.c\t3\tno case',
                    '-\tno function\tabsent.rs\t9\t-', '-\tno function\tf.c\t4\t-'])
                args.named = root / 'named'
                args.named.write_text('same\thost only\n')
                self.assertFalse(core_set.before(args))
                elf.write_bytes(b'different')
                with self.assertRaisesRegex(ValueError, 'No record belongs'):
                    core_set.before(args)

    def test_parent_reach_uses_each_image_and_requires_coverage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ui, lane = root / 'ui', root / 'lane'
            ui.write_bytes(b'ui')
            lane.write_bytes(b'lane')
            tables = {ui: self.TABLE, lane: {self.C: (32, 'a'), self.A: (32, 'b')}}
            for case, elf, address in [('files', ui, self.A + 30), ('web+0', lane, self.A), ('web+1', lane, self.A)]:
                (root / f'{case}.json').write_text(json.dumps(dict(
                    case=case, image={'firmware.elf': core_set.capture.sha(elf)}, marks=packed(mask(address)))))
            args = core_set.argparse.Namespace(parent='parent', tip='tip', records=[root], elf=[ui, lane])
            with patch.object(core_set, 'functions', side_effect=tables.get), \
                    patch.object(core_set, 'changed_lines') as diff, \
                    patch.object(core_set, 'changed_functions', side_effect=lambda elf, table, lines: table), \
                    patch.object(core_set, 'tool', return_value='cat'), redirect_stdout(io.StringIO()) as out:
                core_set.reach(args)
                diff.assert_called_once_with('tip', 'parent')
                self.assertEqual(out.getvalue().splitlines(), ['status\tcase\tfunction', 'reached\tfiles\ta',
                                                                'reached\tweb\tb', 'not reached\t\tc'])
                args.elf = [ui]
                with self.assertRaisesRegex(ValueError, 'No --elf for the image of web'):
                    core_set.reach(args)
                args.elf.append(lane)
                for data in [None, '', 'broken', packed(b'short'), packed(mask())]:
                    row = dict(case='missing', image={'firmware.elf': core_set.capture.sha(lane)})
                    if data is not None:
                        row['marks'] = data
                    (root / 'missing.json').write_text(json.dumps(row))
                    with redirect_stdout(io.StringIO()) as partial, self.assertRaisesRegex(ValueError, 'missing: no coverage'):
                        core_set.reach(args)
                    self.assertEqual(partial.getvalue(), '')


class Unreached(unittest.TestCase):
    def repository(self, root, *versions):
        """One commit for each version of the files."""
        git = lambda *args: subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com', *args],
                                           cwd=root, check=True, capture_output=True, text=True).stdout.strip()
        git('init', '-q')
        commits = []
        for files in versions:
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text)
            git('add', '.')
            git('commit', '--no-gpg-sign', '-q', '-m', 'version')
            commits.append(git('rev-parse', 'HEAD'))
        return commits

    def test_changed_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            old = {'a.c': 'one\ntwo\nthree\nfour\n', 'gone.c': 'x\n', 'ü b.c': 'x\n'}
            # The added lines look like headers of a diff.
            new = {'a.c': 'one\n++ b/other.c\n@@ -1 +9 @@\ntwo\nfour\n', 'gone.c': '', 'ü b.c': 'y\n', 'new.c': 'n\n'}
            parent, candidate = self.repository(root, old, new)
            with patch.object(core_set, 'HERE', root / 'test/ui_screens'):
                self.assertEqual(core_set.changed_lines(parent, candidate),
                                 {'a.c': {2, 3, 4, 5}, 'gone.c': {0, 1}, 'ü b.c': {1}, 'new.c': {1}})
                self.assertEqual(core_set.changed_lines(candidate, parent, neighbors=False),
                                 {'a.c': {3}, 'gone.c': {1}, 'ü b.c': {1}})
                self.assertEqual(core_set.changed_lines(parent, parent), {})
                with self.assertRaises(subprocess.CalledProcessError):
                    core_set.changed_lines(parent, 'missing')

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
    def test_functions_with_a_changed_line(self):
        header = 'static inline __attribute__((always_inline)) int twice(int a) {\n  return a * 2;\n}\n'
        source = """#include "f.h"
int kept(int a) { return a * 3; }
int changed(int a) {
  return a + 1;
}
int caller(int a) { return twice(a) ^ 5; }
int shorter(int a) {
  a ^= 7;
  a *= 5;
  return a;
}
void _start(void) {}
"""
        moved = '\n\n' + source.replace('a + 1', 'a + 2').replace('  a ^= 7;\n', '') + 'int added(int a) { return a - 9; }\n'
        for version in ('4', '5'):
            with self.subTest(dwarf=version), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                commits = self.repository(root, {'rust/src/f.c': source, 'rust/src/f.h': header},
                                          {'rust/src/f.c': moved, 'rust/src/f.h': header.replace('* 2', '* 6')})
                # Rust names its files relative to rust/. The header has an absolute path.
                subprocess.run([core_set.tool('gcc'), '-march=rv32imc', '-mabi=ilp32', '-O1', '-fno-inline', '-nostdlib',
                                f'-gdwarf-{version}', '-Wl,-Ttext=0x42000000', '-iquote', str(root / 'rust/src'),
                                'src/f.c', '-o', '../firmware.elf'], check=True, cwd=root / 'rust')
                elf = root / 'firmware.elf'
                (root / 'firmware.bin').write_bytes(b'')
                address = {name: a for a, (_, name) in core_set.functions(elf).items()}

                def run(code, named=None, image=None, others=(), lanes=()):
                    records = root / 'records'
                    shutil.rmtree(records, ignore_errors=True)
                    records.mkdir()
                    (records / 'r.json').write_text(json.dumps(dict(
                        case='r', image=image or core_set.image(root), marks=packed(mask(*(address[n] for n in code))))))
                    for i, row in enumerate(lanes):
                        (records / f'lane{i}.json').write_text(json.dumps(row))
                    args = core_set.argparse.Namespace(parent=commits[0], candidate=commits[1], elf=[elf, *others], records=[records],
                                                       plan=None, named=named)
                    with redirect_stdout(io.StringIO()) as out, \
                            patch.object(core_set, 'HERE', root / 'test/ui_screens'), \
                            patch.object(core_set.capture, 'sha', wraps=core_set.capture.sha) as sha:
                        failed = core_set.unreached(args)
                    self.assertEqual(sha.call_args_list, [call(path) for path in args.elf])
                    return failed, out.getvalue()

                # `kept` moved to another line and has the same text, so it is not listed.
                failed, text = run(['kept'])
                self.assertTrue(failed)
                self.assertIn('[unnamed] 4\nadded\n  # rust/src/f.c:14\ncaller\n  # rust/src/f.h:2\n'
                              'changed\n  # rust/src/f.c:6\nshorter\n', text)
                # The same image is now the parent of a revert. Report witnesses of the old lines.
                args = core_set.argparse.Namespace(parent=commits[1], tip=commits[0], elf=[elf], records=[root / 'records'])
                (root / 'records/second.json').write_text(json.dumps(dict(
                    case='second', image=core_set.image(root), marks=packed(mask(address['added'], address['caller'])))))
                with redirect_stdout(io.StringIO()) as out, patch.object(core_set, 'HERE', root / 'test/ui_screens'):
                    core_set.reach(args)
                self.assertEqual(out.getvalue().splitlines()[1:], ['reached\tsecond\tadded', 'reached\tsecond\tcaller',
                                                                    'not reached\t\tchanged', 'not reached\t\tshorter'])
                self.assertFalse(run(['added', 'caller', 'changed', 'shorter'])[0])
                failed, text = run(['caller', 'changed', 'shorter'])
                self.assertTrue(failed)
                self.assertIn('[unnamed] 1\nadded\n', text)
                named = root / 'named'
                named.write_text('added\tno caller yet\n')
                failed, text = run(['caller', 'changed', 'shorter'], named=named)
                self.assertFalse(failed)
                self.assertIn('[named] 1 added: no caller yet', text)
                self.assertTrue(run(['added', 'caller', 'changed', 'shorter'], named=named)[0])
                # A lane image of the same commit has other addresses.
                lane = root / 'lane'
                lane.mkdir()
                (lane / 'firmware.bin').write_bytes(b'')
                subprocess.run([core_set.tool('objcopy'), '--change-addresses=0x1000', str(elf),
                                str(lane / 'firmware.elf')], check=True, capture_output=True)
                other = {name: a for a, (_, name) in core_set.functions(lane / 'firmware.elf').items()}
                self.assertNotEqual(other, address)
                lane_image = core_set.image(lane)
                lanes = [dict(case=f'sleep/{i}', image=lane_image, marks=packed(mask(other['added'])))
                         for i in range(3)]
                failed, text = run(['caller', 'changed', 'shorter'], lanes=lanes[:1])
                self.assertTrue(failed)
                self.assertIn('0 of its other images, 1 of unknown images ignored', text)
                failed, text = run(['caller', 'changed', 'shorter'], lanes=lanes[:1], others=[lane / 'firmware.elf'])
                self.assertFalse(failed)
                self.assertIn('1 of its other images, 0 of unknown', text)
                failed, text = run(['caller', 'changed', 'shorter'], lanes=lanes, others=[lane / 'firmware.elf'])
                self.assertFalse(failed)
                self.assertIn('3 of its other images, 0 of unknown', text)
                with self.assertRaisesRegex(ValueError, 'No record belongs to .*lane'):
                    run(['caller'], others=[lane / 'firmware.elf'])
                with self.assertRaisesRegex(ValueError, 'No record belongs to the candidate'):
                    run(['kept'], image={'firmware.bin': '', 'firmware.elf': ''})

    def test_only_a_plain_elf_file_with_a_line_table(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'firmware.elf'
            path.write_bytes(b'\x7fELF\2\1' + bytes(64))
            with self.assertRaisesRegex(ValueError, 'Not a 32-bit'):
                core_set.section(path, '.debug_line')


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
                with tempfile.TemporaryDirectory() as build:
                    for name in ('firmware.bin', 'firmware.elf'):
                        (Path(build) / name).write_text(name)
                    hashes = core_set.image(build)
                    command = [str(emulator), 'run', build, '--out', tmp + '/case/run']
                    subprocess.run(command, check=True)
                marks = Path(tmp).resolve() / 'case/run.coverage'
                self.assertEqual(command[-2:], ['--qemu-arg=-plugin', f'--qemu-arg=/p.so,out={marks}'])
                other = [str(emulator), 'sd', 'get']
                subprocess.run(other, check=True)
                self.assertEqual(len(other), 3)
                self.assertEqual(runs, [(hashes, marks)])
        finally:
            subprocess.Popen = original


if __name__ == '__main__':
    unittest.main()
