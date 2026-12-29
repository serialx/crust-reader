"""Exercise the CLI on a tiny stock-shaped receipt, without QEMU or a blob store."""
from contextlib import redirect_stdout
import copy
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zlib

from PIL import Image

# guard_pair imports panel_reference/reference.py under the name "reference".
spec = importlib.util.spec_from_file_location('step_reference', Path(__file__).with_name('reference.py'))
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)
rec = tool.rec
import groups

NAME = 'x3-o0-d0-empty-files'
EMU = json.loads(tool.INDEX.read_bytes())['emulator']


def save(path, value):
    path.write_text(json.dumps(value, indent=2) + '\n')


def fixture(folder):
    root = folder / NAME
    case = root / NAME
    run = case / 'run'
    for path in (case / 'config', run / 'shots', run / 'frames'):
        path.mkdir(parents=True)
    _, contract = next(rec.definitions([NAME]))
    for file, value in contract['configs'].items():
        save(case / 'config' / file, value)
    steps = case / 'steps.txt'
    steps.write_text('\n'.join(contract['steps']) + '\n')
    seed = {f['destination']: f['sha256'] for f in contract['staged']}
    image = run / 'shots/empty-file-list.png'
    Image.new('1', (8, 8)).save(image)
    (run / 'frames/0001-0ms.png').write_bytes(image.read_bytes())
    sha = rec.capture.sha(image)
    command = ['--out', str(run), '--sd', str(case / 'input.img'), '--input-quiet', '200']
    start = dict(guest_clock=True, timing='accurate', ghosting=False, animate=False, power_hold_ms=None,
                 pacing=rec.capture.pacing(False, 200), card=dict(source=command[3], size_mib=2050))
    (run / 'run.jsonl').write_bytes(rec.encode(start) + b'\n')
    (run / 'console.jsonl').write_text('{"line":"[EPD] displayBuffer mode=2 off=0"}\n')
    rows = ['RESET', rec.panel.transaction(b'\x01\xaa'), rec.panel.transaction(b'\0\x12')]
    (case / 'wire').write_text('RESET 123\n' + '\n'.join(rows[1:]) + '\nEND\n')
    sid = 'empty-file-list'
    screen = dict(id=sid, activity_observed='FileBrowser', activity_expected='FileBrowser',
                  image=str(image.relative_to(root)), png_sha256=sha, startup={}, refresh_requests=['fast'],
                  panel_refreshes=1, controller_refreshes=['full'])
    data = dict(name=NAME, artifact_dir=NAME, machine='x3', group='empty-files', exit_code=0,
                screens=[screen], card_files=seed, seed=seed, contract=contract, command=command,
                script_sha256=rec.capture.sha(steps), input_sha256=contract['inputs'])
    artifacts = {'firmware.elf': rec.STEP57_IMAGES[0][1], 'partitions.bin': '0' * 64, 'bootloader.bin': '0' * 64}
    meta = dict(schema=2, status='passed', emulator=EMU, runs=[data], rtc=rec.capture.RTC,
                artifacts={**artifacts, 'firmware.bin': rec.TRACED})
    save(root / 'manifest.json', meta)
    save(root / 'receipt.json', dict(shots={sid: sha}, refreshes=1, heap=dict(
        marks=[[sid, 2000, 1000, 900]], peaks=[500]), wire=rec.digest('\n'.join(rows).encode())))
    harness = {str(p.relative_to(rec.receipts.ROOT)): rec.capture.sha(p) for p in rec.receipts.HARNESS}
    save(folder / 'receipts.json', dict(environment=dict(emulator=EMU, harness=harness),
         artifacts={**artifacts, 'firmware.bin': rec.IMAGE}, cases=[dict(
             case=NAME, source='capture', files_sha256=rec.receipts.key_digest(rec.receipts.inventory(root)))]))
    return root


class BootRestamp(unittest.TestCase):
    def setUp(self):
        self.old = {key: pair[0] for key, pair in tool.TOOLS66.items()}
        self.new = {key: pair[1] for key, pair in tool.TOOLS66.items()}
        self.index = dict(producers=self.old, cases=['x3-o0-d0-boot', 'x3-o0-d1-boot',
                                                    NAME, NAME.replace('d0', 'd1')])
        self.proof = set(self.index['cases'][:3])

    def test_reviewed_change_requires_both_boot_cases_and_all_groups(self):
        with patch.object(rec, 'producers', return_value=self.new):
            with self.assertRaisesRegex(ValueError, 'at least 60'):
                tool.restamp(self.index, self.proof)
            with patch.object(tool, 'MIN_PROOF', 1):
                tool.restamp(self.index, self.proof)
                with self.assertRaisesRegex(ValueError, 'missing required cases.*d1-boot'):
                    tool.restamp(self.index, self.proof - {'x3-o0-d1-boot'})
                with self.assertRaisesRegex(ValueError, 'every group'):
                    tool.restamp(self.index, self.proof - {NAME})

    def test_other_producer_change_requires_every_case(self):
        for change in ({'fault.py': '0' * 64}, {'capture.py': '1' * 64}):
            with patch.object(rec, 'producers', return_value=self.new | change), patch.object(tool, 'MIN_PROOF', 1):
                with self.assertRaisesRegex(ValueError, 'missing required cases.*d1-empty-files'):
                    tool.restamp(self.index, self.proof)
                tool.restamp(self.index, set(self.index['cases']))

    def test_boot_reach_follows_the_fault_in_the_suite(self):
        suite = copy.deepcopy(rec.core_set.suite())
        group = next(g for g in suite['groups'] if g['id'] == 'empty-files')
        group['fault'] = 'boot-exit'
        with (patch.object(rec.core_set, 'suite', return_value=suite),
              patch.object(rec, 'producers', return_value=self.new)):
            with self.assertRaisesRegex(ValueError, 'missing required cases.*d1-empty-files'):
                tool.restamp(self.index, self.proof)


class Reference(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.source = self.path / 'source'
        self.root = fixture(self.source)
        self.index = self.path / 'index'
        self.store = self.path / 'store'
        self.cli('record', self.source)
        self.data = json.loads(self.index.read_bytes())

    def cli(self, *args):
        with redirect_stdout(io.StringIO()) as out:
            tool.main(list(map(str, ['--index', self.index, '--store', self.store, *args])))
        return out.getvalue()

    def refuse(self, part, *args):
        with self.assertRaisesRegex(ValueError, NAME + '.*' + part):
            self.cli(*args)

    def test_round_trip(self):
        self.assertIn('Protocol unavailable', self.cli('compare', self.source))
        self.assertIn(NAME, self.cli('list'))
        self.assertIn('press:confirm', self.cli('show', NAME, 'steps'))
        self.cli('export-card', NAME, self.path / 'card')
        self.assertEqual((self.path / 'card/.crosspoint/settings.json').read_bytes(),
                         (self.root / NAME / 'config/settings.json').read_bytes())
        self.cli('export-pictures', NAME, self.path / 'pictures')
        self.assertTrue((self.path / 'pictures/frames/0001-0ms.png').is_file())
        archive = self.path / 'a.zip'
        sha = self.cli('export', archive).split()[0]
        self.store = self.path / 'restored'
        self.cli('verify', '--index-only')
        with self.assertRaisesRegex(ValueError, 'SHA-256'):
            self.cli('import', archive, '0' * 64)
        self.cli('import', archive, sha)
        self.cli('verify')
        self.cli('compare', self.source)
        self.refuse('duplicate', 'record', self.source)

    def stale(self):
        self.data['producers']['capture.py'] = '0' * 64
        save(self.index, self.data)

    def test_restamp(self):
        self.stale()
        for verb in [('verify', '--index-only'), ('compare', self.source)]:
            with self.assertRaisesRegex(ValueError, 'producer changed'):
                self.cli(*verb)
        with self.assertRaisesRegex(ValueError, 'at least 60'):
            self.cli('restamp', self.source)
        with patch.object(tool, 'MIN_PROOF', 1):
            self.cli('restamp', self.source)
        result = json.loads(self.index.read_bytes())
        self.assertEqual(result['restamps'], [dict(old=self.data['producers'], new=rec.producers(),
                         count=1, cases_sha256=rec.digest(rec.encode([NAME])))])
        self.assertEqual(result['cases'], self.data['cases'])
        self.cli('verify', '--index-only')
        self.cli('compare', self.source)

    def test_restamp_missing_case(self):
        self.stale()
        self.data['cases'][NAME.replace('d0', 'd1')] = self.data['cases'][NAME]
        save(self.index, self.data)
        with self.assertRaisesRegex(ValueError, 'missing required cases'):
            self.cli('restamp', self.source)

    def test_restamp_other_image(self):
        self.stale()
        path = self.source / 'receipts.json'
        summary = json.loads(path.read_bytes())
        summary['artifacts']['firmware.bin'] = '0' * 64
        save(path, summary)
        with self.assertRaisesRegex(ValueError, 'not step 57'):
            self.cli('restamp', self.source)

    @patch.object(tool, 'MIN_PROOF', 1)
    def test_restamp_requires_a_whole_image_tuple(self):
        self.stale()
        path = self.root / 'manifest.json'
        meta = rec.receipts.read(path)
        batch = self.source / 'receipts.json'
        summary = rec.receipts.read(batch)
        (_, original, traced), (_, mini, other) = rec.STEP57_IMAGES
        for elf, image in [(original, other), (mini, traced), ('0' * 64, traced), (mini, '0' * 64), (mini, other)]:
            with self.subTest(elf=elf, image=image):
                summary['artifacts']['firmware.elf'] = elf
                meta['artifacts'].update({'firmware.elf': elf, 'firmware.bin': image})
                save(path, meta)
                summary['cases'][0]['files_sha256'] = rec.receipts.key_digest(rec.receipts.inventory(self.root))
                save(batch, summary)
                if (elf, image) == (mini, other):
                    self.cli('restamp', self.source)
                else:
                    self.refuse('traced image mismatch', 'restamp', self.source)

    @patch.object(tool, 'MIN_PROOF', 1)
    def test_restamp_checks_other_artifacts_across_batches(self):
        self.stale()
        for path in (self.root / 'manifest.json', self.source / 'receipts.json'):
            data = rec.receipts.read(path)
            data['artifacts']['partitions.bin'] = '1' * 64
            save(path, data)
        self.refuse('other manifest artifacts changed', 'restamp', self.source)

    @patch.object(tool, 'MIN_PROOF', 1)
    def test_restamp_changed_panel(self):
        self.stale()
        wire = self.root / NAME / 'wire'
        wire.write_text(wire.read_text().replace(rec.panel.transaction(bytes([1, 170])),
                                                 rec.panel.transaction(bytes([1, 171]))))
        receipt = self.root / 'receipt.json'
        data = json.loads(receipt.read_bytes())
        data['wire'] = rec.digest('\n'.join(rec.panel.decode(self.root / NAME)['cs']).encode())
        save(receipt, data)
        self.refuse('panel CS row 2', 'restamp', self.source)
        self.assertEqual(json.loads(self.index.read_bytes()), self.data)

    @patch.object(tool, 'MIN_PROOF', 1)
    def test_restamp_changed_picture(self):
        self.stale()
        picture, = (self.root / NAME / 'run/shots').glob('*.png')
        Image.new('1', (8, 8), 1).save(picture)
        self.refuse('picture changed', 'restamp', self.source)
        self.assertEqual(json.loads(self.index.read_bytes()), self.data)

    def test_heap_rise(self):
        path = self.root / 'receipt.json'
        receipt = json.loads(path.read_bytes())
        receipt['heap']['marks'][0][1] -= 300
        save(path, receipt)
        self.refuse('heap stop', 'compare', self.source)

    def test_panel_byte(self):
        wire = self.root / NAME / 'wire'
        wire.write_text(wire.read_text().replace(rec.panel.transaction(b'\x01\xaa'),
                                                 rec.panel.transaction(b'\x01\xab')))
        self.refuse('panel CS row 2', 'compare', self.source)

    def test_missing_refresh(self):
        (self.root / NAME / 'run/console.jsonl').write_bytes(b'')
        self.refuse('refresh', 'compare', self.source)

    def test_stored_file(self):
        path = self.root / 'manifest.json'
        meta = json.loads(path.read_bytes())
        meta['runs'][0]['card_files']['/changed'] = '0' * 64
        save(path, meta)
        self.refuse('Stored files differ.*changed', 'compare', self.source)

    def test_blob(self):
        key = self.data['cases'][NAME]['parts']['panel']
        blob = tool.Store(self.store).path(key)
        blob.unlink()
        self.refuse('panel', 'verify')
        self.refuse('panel', 'show', NAME, 'panel')
        self.refuse('panel', 'export-pictures', NAME, self.path / 'excluded')
        self.refuse('panel', 'export', self.path / 'broken.zip')
        blob.write_bytes(zlib.compress(b'wrong'))
        self.refuse('panel.*digest', 'verify')

    def test_wrong_image(self):
        self.data['cases'][NAME]['image'] = '1' * 64
        save(self.index, self.data)
        self.refuse('image', 'list')
        self.refuse('image', 'verify', '--index-only')
        self.refuse('image', 'compare', self.source)

    def test_absent_case(self):
        self.refuse('index', 'export-card', NAME + '-t2', self.path / 'card')
        self.data['cases'].clear()
        save(self.index, self.data)
        self.refuse('index', 'compare', self.source)

    def test_emulator(self):
        self.assertEqual(rec.emulator(dict(EMU, cli='/somewhere/else')), EMU)
        self.data['emulator']['rom_sha256'] = '0' * 64
        save(self.index, self.data)
        with self.assertRaisesRegex(ValueError, 'emulator'):
            self.cli('verify', '--index-only')

    def test_wire_binary_is_diagnostic(self):
        path = self.source / 'receipts.json'
        summary = rec.receipts.read(path)
        summary['environment']['emulator']['wire_plugin_sha256'] = 'a' * 64
        summary['environment']['emulator']['wire_host_headers_sha256'] = 'c' * 64
        save(path, summary)
        self.cli('compare', self.source)
        self.index = self.path / 'other-index'
        self.cli('record', self.source)
        meta = json.loads(self.cli('show', NAME, 'manifest'))
        self.assertEqual(meta['wire_plugin_sha256'], 'a' * 64)
        self.assertNotIn('wire_plugin_sha256', meta['emulator'])
        self.assertEqual(meta['wire_host_headers_sha256'], 'c' * 64)
        self.assertNotIn('wire_host_headers_sha256', meta['emulator'])
        summary['environment']['emulator']['wire_host_headers_sha256'] = 'd' * 64
        summary['environment']['emulator']['wire_plugin_sha256'] = 'b' * 64
        save(path, summary)
        self.cli('compare', self.source)

    def test_wire_header_boundaries(self):
        import shlex

        include = self.path / 'qemu/include'
        include.mkdir(parents=True)
        plugin = include / 'qemu-plugin.h'
        nested = include / 'detail.h'
        glib = self.path / 'glib.h'
        system = self.path / 'stdio.h'
        files = [plugin, nested, glib, system]
        for header in files:
            header.write_text('initial')
        deps = 'wire.o: ' + shlex.join(map(str, [rec.WIRE, *files]))
        identity = dict(EMU, qemu=str(self.path / 'qemu/bin/qemu'), wire_plugin_sha256='a' * 64)
        del identity['wire_qemu_headers_sha256']
        self.addCleanup(rec.wire_dependencies.cache_clear)
        with patch('wire_identity.subprocess.check_output', side_effect=lambda cmd, **kw:
                          deps if cmd[0] == 'cc' else ''):
            expected = rec.emulator(identity)
            stamped = dict(identity, **expected)
            diagnostics = rec.wire_diagnostics(stamped)
            self.assertEqual(diagnostics['wire_plugin_sha256'], 'a' * 64)
            for header in (glib, system):
                header.write_text('changed')
                rec.wire_dependencies.cache_clear()
                self.assertEqual(rec.emulator(stamped), expected)
                current = rec.wire_diagnostics(stamped)
                self.assertNotEqual(current['wire_host_headers_sha256'], diagnostics['wire_host_headers_sha256'])
                diagnostics = current
            for header in (plugin, nested):
                header.write_text('changed')
                with self.assertRaisesRegex(ValueError, 'wire plugin headers changed'):
                    rec.emulator(stamped)
                header.write_text('initial')

    def test_changed_wire_source_and_headers(self):
        wire = self.path / 'wire.c'
        wire.write_bytes(rec.WIRE.read_bytes() + b'\n')
        with patch.object(rec, 'WIRE', wire):
            for args in [('verify', '--index-only'), ('compare', self.source), ('restamp', self.source)]:
                with self.assertRaisesRegex(ValueError, 'wire.c source changed'):
                    self.cli(*args)
        self.data['emulator']['wire_qemu_headers_sha256'] = '0' * 64
        save(self.index, self.data)
        with self.assertRaisesRegex(ValueError, 'emulator identity changed'):
            self.cli('verify', '--index-only')

    def test_wire_migration_keeps_other_pins(self):
        import published

        old = {k: v for k, v in EMU.items() if not k.startswith('wire_')}
        old['wire_plugin_sha256'] = '93790e9c4270100b0a05e669500c71b54ca85d4939a3fabf3a117ed2e0f3f439'
        before = rec.digest(rec.encode(old))
        self.data['emulator'] = old
        save(self.index, self.data)
        source = self.path / 'recording.py'
        source.write_text(f"EMULATOR = '{before}'\n")
        other = self.path / 'published'
        other.write_bytes(rec.encode(dict(emulator=before)))
        with patch.object(tool, 'INDEX', self.index), patch.object(rec, '__file__', str(source)), \
                patch.object(rec, 'EMULATOR', before), patch.object(published, 'INDEX', other), \
                patch.object(tool, 'MIN_PROOF', 1):
            with self.assertRaisesRegex(ValueError, 'beyond wire'):
                tool.wire_migration(self.data, dict(EMU, rom_sha256='0' * 64))
            self.cli('restamp', self.source)
        proof, = rec.receipts.read(self.index)['restamps']
        self.assertEqual(proof['emulator'], dict(old=before, new=rec.EMULATOR))
        self.assertEqual(rec.receipts.read(other)['emulator'], rec.EMULATOR)
        self.assertEqual(source.read_text(), f"EMULATOR = '{rec.EMULATOR}'\n")
        self.cli('verify', '--index-only')

    def test_case_only(self):
        suite = copy.deepcopy(rec.core_set.suite())
        with patch.object(rec.core_set, 'suite', return_value=suite):
            suite['groups'][-1]['description'] = 'unrelated edit'
            self.cli('verify', '--index-only')
            group = next(g for g in suite['groups'] if g['id'] == 'empty-files')
            group['screens'][0]['steps'].append('press:down')
            self.refuse('contract', 'verify', '--index-only')


class Dependencies(unittest.TestCase):
    def test_frozen_groups(self):
        table = tool.INDEX.with_name('groups.tsv').read_text().splitlines()
        self.assertEqual(table, list(groups.table()))
        names = [n for _, _, cases in groups.groups() for n in cases]
        self.assertCountEqual(names, json.loads(tool.INDEX.read_bytes())['cases'].keys())

    def test_key(self):
        for name, change in [('capture.py', 'steps_for'), ('fixtures.py', 'prepare'),
                             ('receipts.py', 'instrument'), ('stored_card.py', 'seed'),
                             ('lane_kit/B/E/fat35.py', 'image_files'),
                             ('../panel_reference/reference.py', 'wire'), ('network_heap.py', 'read'),
                             ('guard_pair.py', 'trace_build')]:
            with self.subTest(name=name):
                data = (rec.UI / name).read_bytes()
                key = rec.PRODUCERS[name]
                old = rec.source_key(data, key)
                changed = data.replace(f'def {change}('.encode(), f'def {change}(extra, '.encode())
                self.assertNotEqual(old, rec.source_key(changed, key))
        for name in ('compare.py', 'select_cases.py', 'receipt_store.py', 'screens.json'):
            self.assertNotIn(name, rec.PRODUCERS)
        for name, change in [('network_heap.py', 'report'), ('network_heap.py', 'judge'),
                             ('receipts.py', 'selections'), ('stored_card.py', 'compare')]:
            data = (rec.UI / name).read_bytes()
            key = rec.PRODUCERS[name]
            edited = data.replace(f'def {change}('.encode(), f'def {change}(extra, '.encode())
            self.assertNotEqual(data, edited)
            self.assertEqual(rec.source_key(data, key), rec.source_key(edited, key))

    def test_bus(self):
        tagged = b'\x00\x13\x01\x12'
        self.assertEqual(rec.panel.transaction(tagged), '13 2 ' + rec.digest(tagged))
        with self.assertRaisesRegex(ValueError, 'short'):
            list(rec.panel.host_rows(b'\x02\0\0\0\x01'))
        with self.assertRaisesRegex(ValueError, 'D/C'):
            rec.panel.transaction(b'\x02\0')


class Published(unittest.TestCase):
    def test_compare_fresh_receipt(self):
        import crosspoint
        import published
        import sys

        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            root = fixture(directory)
            path = root / 'manifest.json'
            manifest = json.loads(path.read_bytes())
            run, = manifest['runs']
            shot, = run['screens']
            shot['startup'] = dict(controller_refreshes=['full'], panel_refreshes=1)
            save(path, manifest)
            picture = root / shot['image']
            sid = shot['id']
            row = dict(contract=rec.contracts.contract_hash(run['contract'], 'x3'),
                       shots={sid: [published.pixels(picture), shot['png_sha256']]},
                       refresh={'total': 1, 'startup': [0], sid: [0]}, card=list(range(len(run['card_files']))))
            index = directory / 'index'
            data = dict(version=1, image=crosspoint.IMAGE, emulator=rec.EMULATOR, kinds=['full'],
                        files=list(run['card_files'].items()), cases={NAME: row})
            save(index, data)

            def compare(status):
                with patch.object(published, 'INDEX', index), redirect_stdout(io.StringIO()) as output, \
                        patch.object(sys, 'argv', ['crosspoint.py', 'compare', folder]):
                    self.assertEqual(crosspoint.main(), status, output.getvalue())
                return output.getvalue()

            self.assertEqual(compare(0), '')
            with Image.open(picture) as original:
                changed = original.convert('RGB')
            changed.putpixel((1, 1), (1, 0, 0))
            changed.save(picture)
            self.assertIn('picture ' + sid, compare(1))
            row['accepted'] = {'shots': {sid: {'pixels': published.pixels(picture)}}}
            save(index, data)
            self.assertEqual(compare(0), '')
            shot['controller_refreshes'] = ['fast']
            save(path, manifest)
            self.assertIn('refresh ' + sid, compare(1))
            shot['controller_refreshes'] = ['full']
            del run['card_files']['/.crosspoint/settings.json']
            save(path, manifest)
            self.assertIn('card /.crosspoint/settings.json', compare(1))

    def test_pixel_cache_suffix_is_narrow(self):
        import published
        path = '/.crosspoint/epub_25_1_42/img_1_0.'
        files = {path + 'px2': 'a', '/user.px2': 'b'}
        self.assertEqual(published.pixel_caches(files), {path + 'pxc': 'a', '/user.px2': 'b'})
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            published.pixel_caches({**files, path + 'pxc': 'a'})

    def test_sleep_cache_rename_still_requires_one_copy(self):
        import published

        index = {'files': [['old', 'a']]}
        row = {'card': [0], 'accepted': {'card': {'rename': ['old', 'new']}}}

        def changes(files):
            return list(published.card_changes(index, row, None, {'card_files': files}))

        self.assertFalse(changes({'old': 'a'}))
        self.assertFalse(changes({'new': 'a'}))
        self.assertTrue(changes({}))
        self.assertTrue(changes({'new': 'b'}))
        self.assertTrue(changes({'old': 'a', 'new': 'a'}))


class Retirement(unittest.TestCase):
    def setUp(self):
        import crosspoint
        import published

        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.index = self.folder / 'index'
        self.root = fixture(self.folder)
        self.meta = rec.receipts.read(self.root / 'manifest.json')
        self.run, = self.meta['runs']
        screen, = self.run['screens']
        screen['startup'] = dict(controller_refreshes=['full'], panel_refreshes=1)
        self.sid = screen['id']
        self.pixels = published.pixels(self.root / screen['image'])
        self.accepted = {}
        self.row = dict(contract=rec.contracts.contract_hash(self.run['contract'], 'x3'),
                        shots={self.sid: [self.pixels, screen['png_sha256']]},
                        refresh={'total': 1, 'startup': [0], self.sid: [0]},
                        card=list(range(len(self.run['card_files']))), accepted=self.accepted)
        self.data = dict(version=1, image=crosspoint.IMAGE, emulator=rec.EMULATOR, kinds=['full'],
                         files=list(self.run['card_files'].items()), cases={NAME: self.row},
                         excluded={}, causes=dict.fromkeys(['01', '03', '04', 'time'], {}))
        self.refresh_receipt()

    def refresh_receipt(self):
        save(self.root / 'manifest.json', self.meta)
        path = self.folder / 'receipts.json'
        summary = rec.receipts.read(path)
        summary['cases'][0]['files_sha256'] = rec.receipts.key_digest(rec.receipts.inventory(self.root))
        save(path, summary)

    def retire(self, *args, error=None):
        import crosspoint
        import published
        import sys
        from contextlib import redirect_stderr

        save(self.index, self.data)
        original = self.index.read_bytes()
        with patch.object(published, 'INDEX', self.index), redirect_stderr(io.StringIO()) as err, \
                patch.object(sys, 'argv', ['crosspoint.py', 'retire', *map(str, args)]):
            if error:
                with self.assertRaises(SystemExit):
                    crosspoint.main()
                self.assertIn(error, err.getvalue())
                self.assertEqual(original, self.index.read_bytes())
                return
            crosspoint.main()
        return rec.receipts.read(self.index)

    def test_retire_all_and_reject_unknown(self):
        self.accepted.update(shots={self.sid: dict(pixels='old', causes=['01', '04'])},
                             refresh={'total': dict(value=3, causes=['01'])},
                             card=dict(files={}, causes=['03']))
        self.retire('01', 'unknown', error='unknown causes')
        self.retire('01', error='mixed causes')
        result = self.retire('01', '03', '04')
        self.assertNotIn('accepted', result['cases'][NAME])
        self.assertEqual(list(result['causes']), ['time'])

    def test_mixed_picture_needs_new_observation(self):
        change = dict(pixels='old', causes=['01', '04'])
        self.accepted['shots'] = {self.sid: change}
        self.retire('01', '--proof', self.folder, error='distinct remaining')
        self.row['shots'][self.sid][0] = 'published'
        change['pixels'] = self.pixels
        self.retire('01', '--proof', self.folder, error='distinct remaining')
        change['pixels'] = 'old'
        result = self.retire('01', '--proof', self.folder)
        self.assertEqual(result['cases'][NAME]['accepted']['shots'][self.sid],
                         dict(pixels=self.pixels, causes=['04']))
        self.assertNotIn('01', result['causes'])
        self.assertIn('04', result['causes'])

    def test_repaired_overlay_keeps_only_uptime(self):
        prefix = '/screenshots/screenshot-'
        self.accepted['card'] = dict(volatile=dict(screenshots=[[prefix, 'old']]), causes=['time', '03'])
        self.row['card'].append(len(self.data['files']))
        self.data['files'].append([prefix + '1.bmp', 'published'])
        self.retire('03', error='mixed causes')
        self.run['card_files'][prefix + '2.bmp'] = 'old'
        self.refresh_receipt()
        self.retire('03', '--proof', self.folder, error='card /screenshots/')
        self.run['card_files'][prefix + '2.bmp'] = 'published'
        save(self.root / 'manifest.json', self.meta)
        self.retire('03', '--proof', self.folder, error='inventory changed')
        self.refresh_receipt()
        result = self.retire('03', '--proof', self.folder)
        self.assertEqual(result['cases'][NAME]['accepted']['card'],
                         dict(volatile=dict(screenshots=[[prefix, 'published']]), causes=['time']))
        self.assertNotIn('03', result['causes'])
        self.assertIn('time', result['causes'])

    def test_mixed_refresh_and_unrelated_difference(self):
        self.accepted['refresh'] = {'total': dict(value=4, causes=['01', '04'])}
        self.row['refresh']['total'] = 2
        self.row['shots'][self.sid][0] = 'unexpected'
        self.retire('04', '--proof', self.folder, error='picture ' + self.sid)
        self.row['shots'][self.sid][0] = self.pixels
        result = self.retire('04', '--proof', self.folder)
        self.assertEqual(result['cases'][NAME]['accepted']['refresh']['total'],
                         dict(value=1, causes=['01']))

    def test_no_remaining_card_difference(self):
        self.accepted['card'] = dict(volatile=dict(screenshots=[]), causes=['time', '03'])
        self.retire('03', '--proof', self.folder, error='no remaining card difference')

    def test_remove_time_keeps_only_specific_dialog_bytes(self):
        prefix = '/screenshots/screenshot-'
        self.accepted['card'] = dict(volatile=dict(screenshots=[[prefix, 'old']]), causes=['time', '03'])
        self.row['card'].append(len(self.data['files']))
        self.data['files'].append([prefix + '1.bmp', 'published'])
        self.run['card_files'][prefix + '2.bmp'] = 'old'
        self.refresh_receipt()
        self.retire('time', '--proof', self.folder, error='published path')
        self.run['card_files'][prefix + '1.bmp'] = self.run['card_files'].pop(prefix + '2.bmp')
        self.refresh_receipt()
        result = self.retire('time', '--proof', self.folder)
        self.assertEqual(result['cases'][NAME]['accepted']['card'],
                         dict(files={prefix + '1.bmp': 'old'}, causes=['03']))

    def test_remove_time_keeps_only_pixel_suffix(self):
        prefix = '/.crosspoint/epub_1/img_1_0.'
        self.data['causes']['07'] = {}
        self.accepted['card'] = dict(volatile=dict(screenshots=[]), pixel_cache='px2', causes=['07', 'time'])
        self.row['card'].append(len(self.data['files']))
        self.data['files'].append([prefix + 'pxc', 'published'])
        self.run['card_files'][prefix + 'px2'] = 'different'
        self.refresh_receipt()
        self.retire('time', '--proof', self.folder, error='card ' + prefix)
        self.run['card_files'][prefix + 'px2'] = 'published'
        self.refresh_receipt()
        result = self.retire('time', '--proof', self.folder)
        self.assertEqual(result['cases'][NAME]['accepted']['card'], dict(pixel_cache='px2', causes=['07']))

    def test_missing_or_cached_proof(self):
        self.accepted['shots'] = {self.sid: dict(pixels='old', causes=['01', '04'])}
        path = self.folder / 'receipts.json'
        summary = rec.receipts.read(path)
        summary['cases'][0]['source'] = 'cache'
        save(path, summary)
        self.retire('01', '--proof', self.folder, error='fresh Crust capture')
        summary['cases'][0]['case'] = 'another'
        save(path, summary)
        self.retire('01', '--proof', self.folder, error='missing proof cases')


if __name__ == '__main__':
    unittest.main()
