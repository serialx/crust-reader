"""No emulator, published BIN or store needed."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

# guard_pair prepends panel_reference, which also contains test_reference.py.
with patch.object(sys, 'path', sys.path.copy()):
    import crosspoint as cp


class Profile(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = cp.stock()
        cls.suite = cp.core_set.suite()

    def info(self, suffix):
        return cp.classify(self.suite, self.cases['x3-o0-d0-' + suffix])

    def test_published_inventory(self):
        import published

        self.assertLessEqual(published.INDEX.stat().st_size, 1_000_000)
        index = json.loads(published.INDEX.read_bytes())
        self.assertEqual(index['image'], cp.IMAGE)
        self.assertEqual(index['emulator'], cp.rec.EMULATOR)
        cases = index['cases']
        excluded = index['excluded']
        self.assertFalse(cases.keys() & excluded.keys())
        self.assertEqual(cases.keys() | excluded.keys(), self.cases.keys())
        self.assertTrue(all(excluded.values()))
        # Step 59 adds two supplemental groups and the stock dark preview.
        self.assertEqual(len(cases), 416)
        self.assertEqual(sum(len(row['shots']) for row in cases.values()), 1126)
        for name, row in cases.items():
            self.assertFalse(cp.classify(self.suite, self.cases[name])['blockers'], name)
            if name != 'x3-o0-d1-draw-sd-preview':
                self.assertIn('-d0-', name)
            self.assertEqual(list(row['refresh']), ['total', 'startup', *row['shots']], name)
            for window, kinds in row['refresh'].items():
                if window != 'total':
                    for kind in kinds:
                        self.assertTrue(index['kinds'][kind])
            self.assertEqual(len(dict(index['files'][i] for i in row['card'])), len(row['card']))
            accepted = row.get('accepted', {})
            for key in ('shots', 'refresh'):
                self.assertLessEqual(accepted.get(key, {}).keys(), row[key].keys())
            exceptions = [*accepted.get('shots', {}).values(), *accepted.get('refresh', {}).values()]
            if 'card' in accepted:
                exceptions.append(accepted['card'])
            for change in exceptions:
                self.assertTrue(change['causes'], name)
                for code in change['causes']:
                    cause = index['causes'][code]
                    self.assertTrue(cause['category'] and cause['reason'])

    def test_header_and_preview_guards(self):
        import guard_receipts
        import published

        cases = cp.receipts.read(published.INDEX)['cases']
        names = ['x3-o0-d0-roundedraff-home-clock', 'x3-o0-d0-draw-sd-preview-percentage',
                 'x3-o0-d1-draw-sd-preview']
        with patch.object(cp.core_set, 'suite', guard_receipts.guard_suite):
            for name, contract in cp.rec.definitions(names):
                self.assertEqual(cases[name]['contract'], cp.contracts.contract_hash(contract, 'x3'), name)
                self.assertNotIn('accepted', cases[name])
                self.assertEqual([s['id'] for s in contract['screens']], list(cases[name]['shots']))
        preview = self.cases['x3-o0-d0-draw-sd-preview'][0]
        self.assertEqual(self.cases[names[1]][0], dict(preview, id='draw-sd-preview-percentage',
                         settings=dict(preview['settings'], statusBarBattery=1, hideBatteryPercentage=0)))
        self.assertEqual(self.cases[names[2]], (preview, 'x3', 0, 1))

    def test_staging_and_observation_are_different(self):
        self.assertTrue(self.info('general')['theme_probe'])
        self.assertFalse(self.info('general')['blockers'])
        self.assertFalse(self.info('display')['blockers'])
        self.assertEqual(self.info('general-t4')['blockers'], ['grid'])
        self.assertEqual(self.info('home-theme-4')['blockers'], [])
        self.assertIn('fault:wifi-scan', self.info('wifi-populated')['blockers'])
        self.assertIn('ui_oracle', self.info('overlay-plugin')['blockers'])
        self.assertIn('expect-log', self.info('fixture-unknown')['blockers'])
        self.assertTrue(self.info('clock')['crust_logs'])
        self.assertTrue(self.info('fixture-unknown')['crust_logs'])
        self.assertFalse(self.info('reader')['crust_logs'])
        self.assertIn('bookmark-repaint', self.info('bookmarks')['log_checks'])

    def test_all_portable_actions(self):
        for name, selection in self.cases.items():
            self.assertTrue(name.startswith('x3-'))
            if cp.classify(self.suite, selection)['blockers']:
                continue
            group, board, orientation, dark = selection
            watch = cp.capture.watches_start(self.suite, group, orientation, dark)
            before = cp.capture.steps_for(group, board, watch)
            after = cp.release_steps(before)
            self.assertEqual(after[:2], ['wait:10', 'wait-quiet:2'], name)
            start = next(i for i, s in enumerate(before) if s.startswith('mark:before-'))
            self.assertEqual(after[2:], ['wait-quiet:3' if s.startswith('wait-log:') else s
                                         for s in before[start:]], name)

    def test_refuse_unsupported(self):
        for steps in (['press:up', 'mark:before-home'], ['ready', 'mark:before-home', 'expect-log:Home']):
            with self.assertRaises(ValueError):
                cp.release_steps(steps)
        with self.assertRaisesRegex(ValueError, 'expected published'):
            cp.check_image(Path(__file__), {})
        with self.assertRaisesRegex(ValueError, 'requires grid'):
            cp.record('x3-o0-d0-general-t4', None, None, None, None)

    def test_capture_image_digest(self):
        image = Path(__file__)
        with self.assertRaisesRegex(ValueError, 'expected BIN SHA-256'):
            cp.check_image(image, {}, '0' * 64)
        digest = cp.capture.sha(image)
        identity = {}
        for key in ('cli', 'qemu', 'wire_plugin'):
            identity[key] = str(image)
            identity[key + '_sha256'] = digest
        with patch.object(cp.rec, 'emulator', return_value={}), \
                patch.object(cp.rec, 'EMULATOR', cp.rec.digest(cp.rec.encode({}))):
            cp.check_image(image, identity, digest)

    def test_physical_refresh_without_sdk_or_heap(self):
        with tempfile.TemporaryDirectory() as temp:
            case = Path(temp)
            run = case / 'run'
            run.mkdir()
            (run / 'p.png').write_bytes(b'picture')
            rows = [dict(elf=None), dict(step='mark', name='before-p', panel_refreshes=0),
                    dict(step='shot', name='p', file='p.png'),
                    dict(step='mark', name='after-p', panel_refreshes=1),
                    dict(ok=True, metrics=dict(panel_refreshes=1))]
            (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
            (case / 'wire').write_text('RESET 1\n12 1 ' + 'a' * 64 + '\nEND\n')
            contract = dict(screens=[dict(id='p')])
            trace = case / 'panel.trace'
            trace.write_text('uc8279_refresh frames vcom=19 start_ns=35\n')
            parts = cp.observations(case, contract)
            self.assertIsNone(parts['heap'])
            self.assertIsNone(parts['panel']['requests'])
            self.assertEqual(parts['refresh'], dict(controller=['uc8279_refresh frames vcom=19'],
                                                    windows=[('p', 0, 1)]))
            trace.write_text('')
            with self.assertRaisesRegex(ValueError, 'incomplete controller trace'):
                cp.observations(case, contract)
