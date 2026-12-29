"""The receipt store and its refusal paths, without a firmware image or QEMU."""
from argparse import Namespace
from concurrent.futures import Future
from contextlib import nullcontext, redirect_stderr
import copy
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import receipts
from receipt_store import Receipts, digest, inventory, key_digest


class BootTransferTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.name = 'x3-o0-d1-boot-t2'
        self.case = self.root / self.name
        run = self.case / 'run'
        run.mkdir(parents=True)
        (run / 'session.json').write_text('{}')
        events = [dict(qemu=[tmp.name], trace=tmp.name), dict(text='mark:after-boot', panel_refreshes=2),
                  dict(text='heap:boot', ok=True)]
        (run / 'run.jsonl').write_text(''.join(json.dumps(row) + '\n' for row in events))
        self.trace = self.case / 'panel.trace'
        self.trace.write_text('uc8279_refresh frames\n' * 2)

    def test_boot_heap_stays_in_the_contract_but_runs_as_a_session_command(self):
        groups = {g['id']: g for g in receipts.core_set.suite()['groups']}
        for board in ('x3', 'x4'):
            steps = list(receipts.marked_steps(groups['boot'], board))
            self.assertEqual(steps[-3:], ['shot:boot', 'mark:after-boot', 'heap:boot'])
            script = self.case / 'steps.txt'
            script.write_text('\n'.join(steps) + '\n')
            cmd = ['--script', str(script)]
            self.assertEqual(receipts.fault.boot_script(cmd, self.case), steps)
            self.assertEqual(script.read_text().splitlines(), steps)
            self.assertEqual(Path(cmd[1]).read_text().splitlines(), steps[:-1])
            self.assertIn('heap:sd-error', receipts.marked_steps(groups['sd-error'], board))

    def test_boot_refuses_missing_misplaced_or_extra_heap_command(self):
        group = next(g for g in receipts.core_set.suite()['groups'] if g['id'] == 'boot')
        steps = list(receipts.marked_steps(group, 'x3'))
        script = self.case / 'steps.txt'
        for bad in (steps[:-1], steps[:-2] + steps[-2:][::-1], ['heap:early'] + steps[1:]):
            script.write_text('\n'.join(bad) + '\n')
            with self.assertRaisesRegex(ValueError, 'single heap:boot'):
                receipts.fault.boot_script(['--script', str(script)], self.case)

    def test_boot_needs_seventh_step_after_the_mark(self):
        group = next(g for g in receipts.core_set.suite()['groups'] if g['id'] == 'boot')
        steps = list(receipts.marked_steps(group, 'x4'))
        run = self.case / 'run'
        events = [dict(type='step', text=step, ok=True) for step in steps]
        for rows in (events[:-1], events[:-2] + events[-2:][::-1], events[:-1] + [dict(events[-1], ok=False)]):
            (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
            with self.assertRaisesRegex(RuntimeError, 'Boot step'):
                receipts.fault.check_boot_steps(run, steps)

    def test_x4_boot_wire_refuses_a_second_refresh(self):
        name = 'x4-o0-d1-boot'
        case = self.root / name
        self.case.rename(case)
        row = '20 1 ' + 'a' * 64
        (case / 'wire').write_text(f'RESET 0\n{row}\n{row}\nEND\n')
        args = Namespace(staged=self.root, emulator_identity=None, gdb=None)
        identity = dict(cli='cli', qemu=self.root, heap_plugin=self.root)
        with patch('receipts.core_set.capture_cases'), self.assertRaisesRegex(ValueError, 'expected one X4 Boot'):
            receipts.capture_one(args, name, self.root, identity, 1)

    def test_boot_requires_a_hit_even_on_gdb_success(self):
        log = self.case / 'gdb.log'
        log.write_text('Hardware assisted breakpoint 1\n')
        with log.open() as output, self.assertRaisesRegex(RuntimeError, 'Boot exit not confirmed'):
            receipts.fault.wait_for_boot(self.case, Mock(), Mock(**{'poll.return_value': 0}), output, False)

    def test_boot_rejects_a_failed_or_premature_debugger_exit(self):
        log = self.case / 'gdb.log'
        log.write_text(receipts.fault.BOOT_HIT + '\n')
        for code, held in [(-13, False), (0, True)]:
            with self.subTest(code=code), log.open() as output, self.assertRaisesRegex(RuntimeError, 'GDB failed'):
                receipts.fault.wait_for_boot(self.case, Mock(), Mock(**{'poll.return_value': code}), output, held)

    def test_boot_needs_the_final_mark_before_sampling(self):
        log = self.case / 'gdb.log'
        log.write_text(receipts.fault.BOOT_HIT + '\n')
        with log.open() as output, self.assertRaisesRegex(RuntimeError, 'missing final Boot mark'):
            receipts.fault.wait_for_boot(self.case, Mock(), Mock(**{'poll.return_value': None}), output, True)

    def test_wait_for_the_first_refresh_after_the_heap_probe(self):
        def plane_arrives(_):
            control.assert_not_called()
            self.assertEqual(self.trace.read_text().count('uc8279_refresh '), 2)
            self.trace.write_text('uc8279_refresh frames\n' * 3)

        with patch('receipts.subprocess.run') as control, patch('receipts.time.sleep', plane_arrives):
            self.assertEqual(receipts.finish_boot('cli', self.case, Future()), 3)
        self.assertEqual([call.args[0] for call in control.call_args_list],
                         [['cli', 'do', '--session', self.case / 'run', 'hmp:stop'],
                          ['cli', 'stop', '--session', self.case / 'run']])

    def test_timeout_does_not_accept_an_open_transfer(self):
        with patch('receipts.subprocess.run') as control, patch('receipts.time.monotonic', side_effect=[0, 91]):
            with self.assertRaisesRegex(RuntimeError, 'transfer still open'):
                receipts.finish_boot('cli', self.case, Future())
        self.assertEqual(control.call_args.args[0][1], 'stop')

    def test_boot_wire_requires_the_whole_plane_and_released_cs(self):
        def row(command, length=1):
            return f'{command} {length} ' + 'a' * 64

        # The last closed interval at the VAL53 cut was the 0x13 command.
        prefix = ['RESET 0', row('12'), row('12'), row('13')]
        payload, refresh = row('-', 52272), row('12')
        path = self.case / 'wire'
        path.write_text('\n'.join(prefix + [payload, refresh, 'END']))
        self.assertTrue(receipts.boot_transfer_complete(receipts.guard_pair.wire(path)[0]))
        args = Namespace(staged=self.root, emulator_identity=None, gdb=None)
        identity = dict(cli='cli', qemu=self.root, heap_plugin=self.root)
        for tail, error in [(['INCOMPLETE'], 'incomplete capture'), (['END'], 'transfer still open'),
                            ([row('-', 52271), refresh, 'END'], 'transfer still open'),
                            ([payload, 'END'], 'transfer still open'),
                            ([payload, refresh, row('13'), payload, refresh, 'END'], 'expected 3 boot refreshes'),
                            ([payload, refresh, 'INCOMPLETE'], 'incomplete capture')]:
            path.write_text('\n'.join(prefix + tail))
            with self.subTest(tail=tail), patch('receipts.core_set.capture_cases'), \
                    patch('receipts.finish_boot', return_value=3), self.assertRaisesRegex(ValueError, error):
                receipts.capture_one(args, self.name, self.root, identity, 1)


class ReceiptTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.store = Receipts(self.root / 'store')
        self.src = self.root / 'parent'
        self.src.mkdir()
        (self.src / 'wire').write_text('original')
        self.dest = self.root / 'restored'
        self.key = {'case': 'x3-o0-d0-files'}
        self.path = self.store.root / key_digest(self.key)

    def fake_tools(self):
        identity = {}
        for tool, name in dict(qemu='bin/qemu', cli='bin/cli', rom='share/qemu/esp32c3-rom.bin',
                               heap_plugin='plugins/heap.so', wire_plugin='plugins/wire.so').items():
            path = self.root / name
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_text(tool)
            identity[tool] = str(path)
            identity[tool + '_sha256'] = digest(path)
        args = Namespace(build=self.root, staged=self.root, gdb=self.root / 'gdb',
                         emulator_identity=self.root / 'identity.json')
        args.emulator_identity.write_text(json.dumps(identity))
        args.gdb.write_text('gdb')
        for name in receipts.gate_store.ARTIFACTS:
            (self.root / name).write_text(name)
        return args

    def test_each_input_misses(self):
        args = self.fake_tools()
        name = self.key['case']
        _, selection = next(receipts.selections([name]))
        contract = receipts.contracts.expected_contract(receipts.core_set.suite(), *selection)
        key = dict(receipts.inputs(args), case=name, contract=contract)
        self.assertTrue(contract['inputs'])
        self.assertIn('test/ui_screens/receipts.py', key['harness'])
        self.assertIn('firmware.bin', key['artifacts'])
        checksum = self.store.publish(key, self.src)
        for field in key:
            parts = key[field] if isinstance(key[field], dict) else [None]
            for part in parts:
                with self.subTest(field=field, part=part):
                    changed = copy.deepcopy(key)
                    if part is None:
                        changed[field] = 'changed'
                    else:
                        changed[field][part] = 'changed'
                    self.assertIsNone(self.store.restore(changed, self.dest))
        self.assertEqual(self.store.restore(key, self.dest), checksum)
        self.assertEqual(inventory(self.src), inventory(self.dest))
        (self.dest / 'wire').write_text('local edit')
        self.assertEqual(inventory(self.src), inventory(self.store.root / key_digest(key) / 'data'))

    def test_parent_lookup_uses_current_case_contract_and_image(self):
        args = self.fake_tools()
        args.out = self.root / 'dest'
        args.store = self.root / 'store'
        args.slots = [1]
        args.side = 'parent'
        name, selection = next(receipts.selections([self.key['case']]))
        shared = receipts.inputs(args)
        contract = receipts.contracts.expected_contract(receipts.core_set.suite(), *selection)
        key = dict(shared, case=name, contract=contract)
        checksum = self.store.publish(key, self.src)
        with patch.object(receipts, 'slot', side_effect=RuntimeError('fresh capture')):
            row = receipts.take(args, shared, name, selection, None)
            self.assertEqual(row['source'], 'store')
            self.assertEqual(row['entry_sha256'], checksum)
            args.out = self.root / 'miss'
            with patch.object(receipts.contracts, 'expected_contract', return_value=dict(contract, inputs={})):
                with self.assertRaisesRegex(RuntimeError, 'fresh capture'):
                    receipts.take(args, shared, name, selection, None)
            (args.build / 'firmware.bin').write_text('new image')
            with self.assertRaisesRegex(RuntimeError, 'fresh capture'):
                receipts.take(args, receipts.inputs(args), name, selection, None)

    def test_emulator_replaced_in_place(self):
        args = self.fake_tools()
        before = receipts.inputs(args)
        qemu = self.root / 'bin/qemu'
        qemu.write_text('different version')
        with self.assertRaisesRegex(ValueError, 'qemu identity mismatch'):
            receipts.inputs(args)
        identity = receipts.read(args.emulator_identity)
        identity['qemu_sha256'] = digest(qemu)
        args.emulator_identity.write_text(json.dumps(identity))
        self.assertNotEqual(key_digest(before), key_digest(receipts.inputs(args)))

    def test_damage_cannot_escape_or_block_replacement(self):
        for filename in ['data/wire', 'index.json', 'sha256']:
            with self.subTest(filename=filename), redirect_stderr(io.StringIO()):
                self.store.publish(self.key, self.src)
                (self.path / filename).write_text('changed')
                self.assertIsNone(self.store.restore(self.key, self.dest))
                self.assertFalse(self.dest.exists())
                (self.path / filename).unlink()
                self.assertIsNone(self.store.restore(self.key, self.dest))
                self.assertFalse(self.dest.exists())
        self.store.publish(self.key, self.src)
        self.assertTrue(self.store.restore(self.key, self.dest))

    def test_gc_respects_running_captures(self):
        other = {'case': 'other'}
        self.store.publish(self.key, self.src)
        self.store.publish(other, self.src)
        with self.store.hold(key_digest(self.key)):
            with self.store.hold(key_digest(self.key), wait=False) as held:
                self.assertFalse(held)
            self.assertGreater(self.store.gc(0), 0)
            self.assertTrue(self.path.exists())
            self.assertFalse((self.store.root / key_digest(other)).exists())
        self.assertEqual(self.store.gc(0), 0)
        self.assertFalse(self.path.exists())

    def test_candidate_and_network_always_capture(self):
        def fresh(args, name, root, identity, slot):
            root.mkdir()
            (root / 'receipt.json').write_text(json.dumps(dict(
                wire='raw', refreshes=1, heap=dict(marks=[['a', 1, 2, 3]], peaks=[1]))))

        with patch.object(receipts, 'Receipts', side_effect=AssertionError('store accessed')), \
                patch.object(receipts, 'slot', return_value=nullcontext(1)), \
                patch.object(receipts, 'capture_one', side_effect=fresh) as run, \
                patch.object(receipts.compare, 'compare', return_value={'passed': True}):
            args = Namespace(side='parent', out=self.root / 'runs', slots=[1], parent=self.src)
            row = receipts.take(args, {'emulator': {}}, 'opds/x3-o0-d0-book', None, None)
            self.assertEqual(row['source'], 'capture')
            name = self.key['case']
            args.side = 'candidate'
            fresh(args, name, self.src / name, {}, 1)
            previous = dict(files_sha256=key_digest(inventory(self.src / name)))
            row = receipts.take(args, {'emulator': {}}, name, ({},), previous)
            self.assertTrue(row['passed'])
            self.assertEqual(row['source'], 'capture')
            self.assertEqual(run.call_count, 2)

    def test_opds_sd_difference_fails_even_with_matching_wire_and_shots(self):
        name = 'opds/x3-o0-d0-cancel'
        args = Namespace(side='candidate', out=self.root / 'runs', slots=[1], parent=self.src)

        def fresh(args, name, root, identity, slot):
            root.mkdir(parents=True)
            (root / 'receipt.json').write_text(json.dumps(dict(
                shots={'end': 'same'}, wire='same', refreshes=19, heap=dict(marks=[['a', 1, 2, 3]], peaks=[1]))))
            (root / 'files.json').write_text(json.dumps({'/.crosspoint/settings.json': 'same'}))

        parent = self.src / name
        fresh(args, name, parent, {}, 1)
        (parent / 'files.json').write_text(json.dumps({'/.crosspoint/settings.json': 'changed'}))
        previous = dict(slot=1, files_sha256=key_digest(inventory(parent)))
        with patch.object(receipts, 'slot', return_value=nullcontext(1)), \
                patch.object(receipts, 'capture_one', side_effect=fresh):
            row = receipts.take(args, {'emulator': {}}, name, None, previous)
        self.assertTrue(row['wire_equal'] and row['pictures']['passed'])
        self.assertFalse(row['sd_equal'])
        self.assertFalse(row['passed'])


if __name__ == '__main__':
    unittest.main()
