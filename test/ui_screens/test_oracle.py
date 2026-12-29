"""Host checks for comparison failures and deterministic public fixtures."""
import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from PIL import Image
from compare import compare, reference_matches
from fixtures import epub, prepare
from capture import DEFAULT_SLEEP_X3, HERE, steps_for, summarize

MEMORY_LOG = ('[30110] [INF] [MEM] Free: 196292 bytes, Total: 254328 bytes, '
              'Min Free: 138764 bytes, MaxAlloc: 114676 bytes')
FAST_LOG = '[SSD1677] FAST refresh 299ms (ctrl2=0xfc, seq)'


class OracleTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.old = self.root / 'old'
        self.new = self.root / 'new'
        for path in [self.old, self.new]:
            path.mkdir()
            Image.new('RGB', (3, 2), 'white').save(path / 'screen.png')
            self.write_manifest(path)

    def write_manifest(self, path, machine='x3', **changes):
        screen = {'id': 'home', 'image': 'screen.png', 'png_sha256': hashlib.sha256((path/'screen.png').read_bytes()).hexdigest(),
                  'refresh_requests': ['half', 'fast'], 'panel_refreshes': 2,
                  'startup': {'refresh_requests': ['fast'], 'controller_refreshes': ['wave'], 'panel_refreshes': 1}}
        screen.update(changes)
        data = {'schema': 2, 'status': 'passed', 'suite_sha256': 'suite', 'emulator': 'pinned', 'rtc': 'fixed',
                'sleep': 'off', 'turbo': False, 'ghosting': False,
                'runs': [{'name': machine, 'exit_code': 0, 'screens': [screen]}]}
        (path / 'manifest.json').write_text(json.dumps(data))

    def test_identical(self):
        self.assertTrue(compare(self.old, self.new)['passed'])

    def test_sd_error_finishes_after_the_boot_capture(self):
        suite = json.loads((HERE / 'screens.json').read_text())
        group, = [g for g in suite['groups'] if g['id'] == 'sd-error']
        steps = steps_for(group, 'x3')
        self.assertEqual(steps[-4:], ['shot:sd-error', 'mark:after-sd-error', 'hmp:cont',
                                      'wait-log:Entering deep sleep'])
        self.assertNotIn('hmp:cont', steps_for(group, 'x4'))

    def test_same_wrong_dark_cover_on_both_sides(self):
        for root in (self.old, self.new):
            self.write_manifest(root, machine='x3-o0-d1-home-cold-covers', id='home-cold-covers')
        result = compare(self.old, self.new)
        self.assertTrue(result['results'][0]['pixels_equal'])
        self.assertFalse(result['results'][0]['reference_ok'])
        self.assertFalse(result['passed'])

    def test_one_pixel(self):
        image = Image.open(self.new / 'screen.png').convert('RGB')
        image.putpixel((2, 1), (0, 0, 0))
        image.save(self.new / 'screen.png')
        self.write_manifest(self.new)
        result = compare(self.old, self.new)
        self.assertFalse(result['passed'])
        self.assertEqual(result['results'][0]['different_pixels'], 1)
        self.assertEqual(result['results'][0]['bbox'], (2, 1, 3, 2))

    def test_mode_order(self):
        self.write_manifest(self.new, refresh_requests=['fast', 'half'])
        self.assertFalse(compare(self.old, self.new)['passed'])

    def test_theme_trace_differs_with_identical_final_pixels_and_counts(self):
        trace = ['[UI] Using Lyra theme', '[EPD] displayWindow 10,20 30x40']
        self.write_manifest(self.old, theme_trace=trace)
        for changed in [trace[::-1], trace[:1], trace[:1] + ['[EPD] displayWindow 11,20 30x40']]:
            self.write_manifest(self.new, theme_trace=changed)
            result = compare(self.old, self.new)
            self.assertEqual(result['equal_pixels'], 1)
            self.assertTrue(result['results'][0]['panel_count_equal'])
            self.assertFalse(result['passed'])
            self.assertEqual(result['equal_refresh'], 0)
        self.write_manifest(self.new, theme_trace=trace, theme={'installed': 0, 'stored': 1})
        with self.assertRaisesRegex(ValueError, 'Theme observation mismatch'):
            compare(self.old, self.new)

    def test_virtual_wifi_row_swap_fails_comparison(self):
        from PIL import ImageDraw

        group = next(g for g in json.loads((HERE / 'screens.json').read_text())['groups']
                     if g['id'] == 'wifi-populated')
        self.assertEqual(group['fault'], 'wifi-scan')
        for machine in ('x3', 'x4'):
            steps = steps_for(group, machine)
            shot = steps.index('shot:wifi-list')
            self.assertEqual(steps[shot - 5:shot], ['press:confirm', 'mark:scan-started',
                                                   'wait-log:Wi-Fi bands=', 'wait-log:Wi-Fi bands=', 'wait-quiet:1'])
        names = ['PICSimLabWifi', 'Espressif', 'MasseyWifi']
        for root, rows in [(self.old, names), (self.new, [names[1], names[0], names[2]])]:
            image = Image.new('RGB', (160, 60), 'white')
            draw = ImageDraw.Draw(image)
            for i, ssid in enumerate(rows):
                draw.text((0, i * 20), ssid, fill='black')
            image.save(root / 'screen.png')
            self.write_manifest(root, machine='x3-o0-d0-wifi-populated', id=group['screens'][0]['id'])
        result = compare(self.old, self.new)
        self.assertFalse(result['passed'])
        self.assertTrue(result['results'][0]['refresh_equal'])
        self.assertGreater(result['results'][0]['different_pixels'], 0)

    def test_refresh_count(self):
        self.write_manifest(self.new, panel_refreshes=3)
        self.assertFalse(compare(self.old, self.new)['passed'])

    def test_controller_waveform(self):
        self.write_manifest(self.new, controller_refreshes=['different waveform'])
        self.assertFalse(compare(self.old, self.new)['passed'])

    def capture_refresh(self, root, lines):
        run = root / 'case/run'
        run.mkdir(parents=True, exist_ok=True)
        (run / 'screen.png').write_bytes((root / 'screen.png').read_bytes())
        rows = [
            {'step': 'mark', 'name': 'before-home', 't': 1, 'guest_ms': 0,
             'panel_refreshes': 0, 'panel_refresh_ms': 0},
            {'step': 'shot', 'name': 'home', 't': 3, 'file': 'screen.png',
             'pixels_sha256': 'pixels', 'size': [3, 2]},
            {'step': 'mark', 'name': 'after-home', 't': 4, 'guest_ms': 300,
             'panel_refreshes': 1, 'panel_refresh_ms': 300},
        ]
        logs = [{'t': 2, 'line': line} for line in ['Entering activity: Home', *lines]]
        (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
        (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
        group = {'id': 'home', 'screens': [{'id': 'home', 'activity': 'Home'}]}
        screen = summarize(run, group, 'x4')[0]
        self.write_manifest(root, machine='x4', **screen)
        return screen

    def test_memory_log_splits_ssd1677_prefix(self):
        screen = self.capture_refresh(self.new, ['[SS' + MEMORY_LOG, FAST_LOG[3:]])
        self.assertEqual(screen['controller_refreshes'], ['fast (ctrl2=0xfc, seq)'])
        self.assertEqual(screen['startup']['controller_refreshes'], screen['controller_refreshes'])

    def test_split_refresh_keeps_every_field_and_completion_time(self):
        from capture import refresh_rows

        for line in [FAST_LOG, '[SSD1677] FULL refresh 300ms (ctrl2=0xcc)',
                     '[EPD] displayBuffer mode=1 off=0', '[EPD] displayGrayBuffer',
                     '[EPD] displayWindow 12,34 56x78']:
            for cut in range(1, len(line) + 1):
                with self.subTest(line=line, cut=cut):
                    rows = [{'t': 1, 'line': line[:cut] + MEMORY_LOG}, {'t': 2, 'line': line[cut:]}]
                    self.assertEqual(refresh_rows(rows), [{'t': 2, 'line': line}])

    def test_panel_group_reads_the_trace_of_its_panel(self):
        self.capture_refresh(self.new, [])  # writes the run
        case = self.new / 'case'
        group = {'id': 'home', 'panel': 'uc8179', 'screens': [{'id': 'home', 'activity': 'Home'}]}
        trace = 'uc8179_refresh uc8279_68=0 psr=0x1f pll=0x0f partial=0 frames=5 busy_us=9'
        (case / 'panel.trace').write_text(f'12@3.4:{trace} start_ns=77\nuc8279_plane_write cmd=0x10\n')
        screen, = summarize(case / 'run', group, 'x4')
        self.assertEqual(screen['controller_refreshes'], [trace])
        self.assertEqual(screen['startup']['controller_refreshes'], [trace])
        self.assertIn('UC8179 panel trace', screen['refresh_source'])
        (case / 'panel.trace').write_text('')
        with self.assertRaisesRegex(RuntimeError, 'incomplete startup'):
            summarize(case / 'run', group, 'x4')

    def test_missing_controller_record_still_differs(self):
        self.capture_refresh(self.old, [FAST_LOG])
        for lines in [[MEMORY_LOG], [MEMORY_LOG, FAST_LOG[3:]], ['[SS' + MEMORY_LOG, FAST_LOG[4:]],
                      ['[SSunrelated', FAST_LOG[3:]],
                      ['[SS' + MEMORY_LOG, 'unrelated', FAST_LOG[3:]],
                      ['[SS' + MEMORY_LOG, FAST_LOG[3:].replace('0xfc', '0xcc')]]:
            with self.subTest(lines=lines):
                self.capture_refresh(self.new, lines)
                result = compare(self.old, self.new)
                self.assertFalse(result['passed'])
                row = result['results'][0]
                self.assertTrue(row['panel_count_equal'])
                self.assertFalse(row['refresh_equal'])
                self.assertFalse(row['startup_equal'])

    def test_unexpected_activity(self):
        self.write_manifest(self.new, activity_expected='Home', activity_observed='Settings')
        with self.assertRaisesRegex(ValueError, 'Unexpected activity'):
            compare(self.old, self.new)

    def test_source_inventory(self):
        here = Path(__file__).resolve().parent
        repo = here.parents[1]
        coverage = json.loads((here / 'coverage.json').read_text())
        actual = {str(p.relative_to(repo)) for p in (repo / 'src/activities').rglob('*.cpp')}
        declared = [r['source'] for r in coverage['sources']]
        self.assertEqual(actual, {p for p in declared if p.endswith('.cpp')})
        for source in declared:
            self.assertTrue((repo / source).is_file(), source)
        self.assertEqual(len(declared), len(set(declared)))
        groups = {g['id'] for g in json.loads((here / 'screens.json').read_text())['groups']}
        for row in coverage['sources']:
            self.assertTrue(set(row.get('groups', [])).issubset(groups), row['source'])

    def test_dimensions(self):
        Image.new('RGB', (2, 3), 'white').save(self.new / 'screen.png')
        self.write_manifest(self.new)
        self.assertFalse(compare(self.old, self.new)['passed'])

    def test_tampering(self):
        (self.new / 'screen.png').write_bytes(b'broken')
        with self.assertRaisesRegex(ValueError, 'changed after capture'):
            compare(self.old, self.new)

    def test_missing_screen(self):
        self.write_manifest(self.new, id='different')
        with self.assertRaisesRegex(ValueError, 'Screen sets differ'):
            compare(self.old, self.new)

    def test_incomplete(self):
        path = self.new / 'manifest.json'
        data = json.loads(path.read_text()); data['status'] = 'failed'
        path.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, 'Incomplete capture'):
            compare(self.old, self.new)

    def test_fixture_determinism(self):
        a, b = self.root / 'a.epub', self.root / 'b.epub'
        epub(a); epub(b)
        self.assertEqual(a.read_bytes(), b.read_bytes())

    def test_chapter_error_uses_a_mismatched_tag_and_two_crosspoint_references(self):
        from zipfile import ZipFile

        suite = json.loads((HERE / 'screens.json').read_text())
        group, = [g for g in suite['groups'] if g['id'] == 'reader-index-failed']
        prepare(self.root, group['fixture'])
        with ZipFile(self.root / 'assets/Oracle.epub') as book:
            self.assertEqual(book.read('one.xhtml'), b'<html><body><p>Oracle</body></html>')
        for dark in (0, 1):
            key = f"x3-o0-d{dark}-{group['id']}/{group['screens'][0]['id']}"
            blank = Image.new('L', (528, 792), 255 * (1 - dark))
            self.assertFalse(reference_matches(key, blank, self.root, {}))

    def test_sync_and_save_wait_for_the_final_paint_after_confirm(self):
        groups = {g['id']: g for g in json.loads((HERE / 'screens.json').read_text())['groups']}
        wifi = ['wait-log:Wi-Fi bands=', 'wait-log:Wi-Fi bands=']
        clipping = ['wait-log:Reader action popup bands=', 'wait-log:Rendered page in']
        for group, screen, paints in [('clock', 'clock-sync-wifi', wifi),
                                      ('reader-sync', 'reader-sync', wifi),
                                      ('clippings', 'clipping-save', clipping)]:
            for machine in groups[group].get('machines', ['x3', 'x4']):
                with self.subTest(screen=screen, machine=machine):
                    steps = steps_for(groups[group], machine)
                    shot = steps.index('shot:' + screen)
                    self.assertEqual(steps[shot - 4:shot], ['press:confirm', *paints, 'wait-quiet:1'])

    def test_first_x3_xtc_shot_waits_for_all_panel_passes(self):
        groups = {g['id']: g for g in json.loads((HERE / 'screens.json').read_text())['groups']}
        for group, page in [('xtc', 'xtc-page'), ('xtc-visits', 'xtc-visit-page')]:
            with self.subTest(group=group):
                steps = steps_for(groups[group], 'x3')
                shot = steps.index('shot:' + page)
                self.assertEqual(steps[shot - 3:shot], ['press:confirm', 'wait-log:Rendered page', 'wait-quiet:1'])

    def test_every_sleep_capture_waits_for_completion_then_panel_quiet(self):
        suite = json.loads((HERE / 'screens.json').read_text())
        for group in suite['groups']:
            for machine in group.get('machines', ['x3', 'x4']):
                steps = steps_for(group, machine)
                for screen in group['screens']:
                    if machine not in screen.get('machines', ['x3', 'x4']):
                        continue
                    start = steps.index('mark:before-' + screen['id'])
                    end = steps.index('shot:' + screen['id'])
                    interval = steps[start:end]
                    with self.subTest(group=group['id'], machine=machine, screen=screen['id']):
                        if screen['activity'] == 'Sleep':
                            self.assertEqual(interval[-2:], ['wait-log:Entering deep sleep', 'wait-quiet:1'])
                        else:
                            self.assertNotIn('wait-log:Entering deep sleep', interval)

    def test_sleep_completion_must_precede_capture_in_its_own_interval(self):
        run = self.root / 'case/run'
        run.mkdir(parents=True)
        Image.new('RGB', (3, 2), 'white').save(run / 'sleep.png')
        rows = [
            {'step': 'mark', 'name': 'before-sleep', 't': 4, 'guest_ms': 4000,
             'panel_refreshes': 0, 'panel_refresh_ms': 0},
            {'step': 'shot', 'name': 'sleep', 't': 6, 'file': 'sleep.png',
             'pixels_sha256': 'pixels', 'size': [3, 2]},
            {'step': 'mark', 'name': 'after-sleep', 't': 7, 'guest_ms': 7000,
             'panel_refreshes': 0, 'panel_refresh_ms': 0},
        ]
        (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
        group = {'id': 'sleep', 'screens': [{'id': 'sleep', 'activity': 'Sleep'}]}
        for timestamp in [None, 3, 6.5, 5]:
            logs = [{'t': 4, 'line': 'Entering activity: Sleep'}]
            if timestamp is not None:
                logs.append({'t': timestamp, 'line': '[MAIN] Entering deep sleep'})
            logs.sort(key=lambda row: row['t'])
            (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
            with self.subTest(completion_time=timestamp):
                if timestamp == 5:
                    self.assertEqual(summarize(run, group, 'x3')[0]['activity_observed'], 'Sleep')
                else:
                    with self.assertRaisesRegex(RuntimeError, 'sleep completion missing'):
                        summarize(run, group, 'x3')

    def test_sleep_copy_refusal_needs_reason_and_default_picture(self):
        run = self.root / 'refused/run'
        run.mkdir(parents=True)
        sid = 'sleep-copy-refused'
        group = {'id': sid, 'screens': [{'id': sid, 'activity': 'Sleep'}]}
        (run / 'sleep.png').write_bytes((self.old / 'screen.png').read_bytes())
        reason = 'Sleep picture /sleep-overlay.png left out: out of memory'
        for message, pixels, failure in [(reason, DEFAULT_SLEEP_X3, None),
                                         (reason, 'previous page', 'expected default sleep picture'),
                                         (reason, 'partial overlay', 'expected default sleep picture'),
                                         ('out of memory', DEFAULT_SLEEP_X3, 'missing overlay refusal')]:
            with self.subTest(message=message, pixels=pixels):
                rows = [
                    dict(step='mark', name='before-' + sid, t=1, guest_ms=1, panel_refreshes=0, panel_refresh_ms=0),
                    dict(step='shot', name=sid, t=4, file='sleep.png', pixels_sha256=pixels, size=[528, 792]),
                    dict(step='mark', name='after-' + sid, t=5, guest_ms=5, panel_refreshes=0, panel_refresh_ms=0),
                ]
                logs = [dict(t=0, line=reason), dict(t=1, line='Entering activity: Sleep'),
                        dict(t=2, line=message), dict(t=3, line='Entering deep sleep')]
                (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
                (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
                if failure:
                    with self.assertRaisesRegex(RuntimeError, failure):
                        summarize(run, group, 'x3')
                else:
                    self.assertEqual(summarize(run, group, 'x3')[0]['pixels_sha256'], DEFAULT_SLEEP_X3)

    def test_startup_home_before_ready_is_extracted(self):
        run = self.root / 'case/run'
        run.mkdir(parents=True)
        Image.new('RGB', (3, 2), 'white').save(run / 'home.png')
        rows = [
            {'step': 'mark', 'name': 'before-home', 't': 4, 'guest_ms': 4000,
             'panel_refreshes': 2, 'panel_refresh_ms': 600},
            {'step': 'shot', 'name': 'home', 't': 5, 'file': 'home.png',
             'pixels_sha256': 'pixels', 'size': [3, 2]},
            {'step': 'mark', 'name': 'after-home', 't': 6, 'guest_ms': 6000,
             'panel_refreshes': 2, 'panel_refresh_ms': 600},
        ]
        logs = [{'t': 1, 'line': 'Entering activity: Home'},
                {'t': 2, 'line': '[EPD] displayBuffer mode=2 off=0'},
                {'t': 3, 'line': '[EPD] displayBuffer mode=1 off=0'}]
        (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
        (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
        (run.parent / 'panel.trace').write_text('uc8279_refresh first\nuc8279_refresh second\n')
        result = summarize(run, {'id': 'home', 'screens': [{'id': 'home', 'activity': 'Home'}]}, 'x3')[0]
        self.assertEqual(result['refresh_requests'], [])
        self.assertEqual(result['panel_refreshes'], 0)
        self.assertEqual(result['startup'], {'refresh_requests': ['fast', 'half'],
                         'controller_refreshes': ['uc8279_refresh first', 'uc8279_refresh second'],
                         'panel_refreshes': 2})

    def test_x4_boot_receipt_stops_at_the_single_refresh(self):
        run = self.root / 'case/run'
        run.mkdir(parents=True)
        Image.new('RGB', (3, 2), 'white').save(run / 'boot.png')
        rows = [
            dict(step='mark', name='before-boot', t=0, guest_ms=0, panel_refreshes=0, panel_refresh_ms=0),
            dict(step='shot', name='boot', t=1, file='boot.png', pixels_sha256='pixels', size=[3, 2]),
            dict(step='mark', name='after-boot', t=1.01, guest_ms=1411, panel_refreshes=1, panel_refresh_ms=299),
            dict(step='heap', name='boot', t=1.1, ok=True),
            dict(type='hold', ended='stopped'),
        ]
        logs = [dict(t=.2, line='Entering activity: Boot'),
                dict(t=.9, line='[SSD1677] HALF refresh 299ms (ctrl2=0xd7, seq)')]
        (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, rows)))
        (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
        group = {'id': 'boot', 'screens': [{'id': 'boot', 'activity': 'Boot'}]}
        result, = summarize(run, group, 'x4')
        self.assertEqual(result['activity_observed'], 'Boot')
        self.assertEqual(result['panel_refreshes'], 1)
        self.assertEqual(result['controller_refreshes'], ['half (ctrl2=0xd7, seq)'])

    def test_boot_completion_log_after_marker(self):
        run = self.root / 'case/run'
        run.mkdir(parents=True)
        Image.new('RGB', (3, 2), 'white').save(run / 'boot.png')
        records = [
            {'step': 'mark', 'name': 'before-boot', 't': 0, 'guest_ms': 0,
             'panel_refreshes': 0, 'panel_refresh_ms': 0},
            {'step': 'shot', 'name': 'boot', 't': 1, 'file': 'boot.png',
             'pixels_sha256': 'pixels', 'size': [3, 2]},
            {'step': 'mark', 'name': 'after-boot', 't': 1.001, 'guest_ms': 300,
             'panel_refreshes': 1, 'panel_refresh_ms': 300},
        ]
        logs = [{'t': .1, 'line': 'Entering activity: Boot'},
                {'t': .2, 'line': '[EPD] displayBuffer mode=2 off=0'},
                {'t': 1.002, 'line': '[SSD1677] HALF refresh 300ms (ctrl2=0xd7, seq)'}]
        (run / 'run.jsonl').write_text('\n'.join(map(json.dumps, records)))
        (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
        group = {'id': 'boot', 'screens': [{'id': 'boot', 'activity': 'Boot'}]}
        result = summarize(run, group, 'x4')[0]
        self.assertEqual(result['controller_refreshes'], ['half (ctrl2=0xd7, seq)'])
        self.assertEqual(result['refresh_requests'], ['fast'])
        logs.append({'t': 1.1, 'line': '[SSD1677] FAST refresh 300ms (ctrl2=0xfc, seq)'})
        (run / 'console.jsonl').write_text('\n'.join(map(json.dumps, logs)))
        with self.assertRaisesRegex(RuntimeError, 'boot controller log/count mismatch'):
            summarize(run, group, 'x4')


if __name__ == '__main__':
    unittest.main()
