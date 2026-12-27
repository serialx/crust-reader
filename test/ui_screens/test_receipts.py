"""The receipt store and its refusal paths, without a firmware image or QEMU."""
from argparse import Namespace
from contextlib import nullcontext, redirect_stderr
import copy
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import receipts
from receipt_store import Receipts, digest, inventory, key_digest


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
