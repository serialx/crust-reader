"""Regression checks for startup, recording contracts, relocation and selection."""
import copy
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image
from assemble import assemble
from capture import HERE, PANELS, check_awake, save, sha, steps_for, summarize, watches_start
from compare import compare
from contracts import contract_hash, declared_cases, expected_contract, executable_identity, input_files, validate_recording
from fixtures import prepare


class ContractTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / 'source'
        self.suite = json.loads((HERE / 'screens.json').read_text())
        self.group = next(g for g in self.suite['groups'] if g['id'] == 'sleep-custom-image')
        self.contract = expected_contract(self.suite, self.group, 'x3', 0, 0)
        self.case = self.source / 'x3-o0-d0-sleep-custom-image'
        (self.case / 'config').mkdir(parents=True)
        for name, contents in self.contract['configs'].items():
            save(self.case / 'config' / name, contents)
        assets = prepare(self.case, self.contract['fixture'])
        (self.case / 'steps.txt').write_text('\n'.join(self.contract['steps']) + '\n')
        puts = [(p, '/.crosspoint') for p in sorted((self.case / 'config').iterdir())] + assets
        cmd = ['eink-qemu', '--out', str(self.case / 'run'), '--input-quiet', '200']
        for path, target in puts:
            cmd += ['--put', str(path) + '=' + target]
        (self.case / 'run').mkdir()
        start = {'card': {'staged': [{'host': str(p), 'card_dir': t} for p, t in puts]},
                 'pacing': {'input_quiet_ms': 200, 'key_hold_ms': 150, 'panel_idle_ms': 300, 'settle_ms': 20}}
        (self.case / 'run/run.jsonl').write_text(json.dumps(start) + '\n')
        self.run = {'name': self.case.name, 'machine': 'x3', 'orientation': 0, 'dark': 0,
                    'group': self.group['id'], 'command': cmd, 'exit_code': 0, 'host_seconds': 1,
                    'artifact_dir': self.case.name, 'contract': self.contract,
                    'input_sha256': input_files(self.case), 'script_sha256': sha(self.case / 'steps.txt')}

    def test_gauge_is_part_of_the_recording(self):
        group = dict(self.group, gauge={'soc': 71, 'charging': True})
        expected = expected_contract(self.suite, group, 'x3', 0, 0)
        self.assertNotEqual(contract_hash(expected, 'x3'), contract_hash(self.contract, 'x3'))
        self.run['contract'] = expected
        self.run['command'] += ['--qemu-arg=-global', '--qemu-arg=bq27220.soc=71',
                                '--qemu-arg=-global', '--qemu-arg=bq27220.current-ma=80']
        validate_recording(self.case, self.run, expected)
        self.run['command'] += ['--qemu-arg=-global', '--qemu-arg=bq27220.soc=71']
        with self.assertRaisesRegex(ValueError, 'Gauge changed'):
            validate_recording(self.case, self.run, expected)
        del self.run['command'][-2:]
        self.run['command'][-3] = '--qemu-arg=bq27220.soc=70'
        with self.assertRaisesRegex(ValueError, 'Gauge changed'):
            validate_recording(self.case, self.run, expected)
        with self.assertRaisesRegex(ValueError, 'requires X3'):
            expected_contract(self.suite, group, 'x4', 0, 0)

    def add_optional_font(self):
        font = self.case / 'assets/.fonts/Demo/Demo_14.cpfont'
        font.parent.mkdir(parents=True)
        font.write_bytes(b'font fixture')
        files = {'Demo/Demo_14.cpfont': sha(font)}
        try:
            contract = expected_contract(self.suite, self.group, 'x3', 0, 0, font_files=files)
        except TypeError as error:
            self.fail(f'Optional font inputs cannot be declared: {error}')
        self.run['contract'] = contract
        self.run['input_sha256'] = input_files(self.case)
        directory = self.case / 'assets/.fonts'
        self.run['command'] += ['--put', str(directory) + '=/']
        path = self.case / 'run/run.jsonl'
        start = json.loads(path.read_text())
        start['card']['staged'].append({'host': str(directory), 'card_dir': '/'})
        path.write_text(json.dumps(start) + '\n')
        return font, contract

    def test_fixture_extras(self):
        def staged(name, kind):
            case = self.root / name
            case.mkdir()
            files = {}
            for source, target in prepare(case, kind):
                for path in sorted(source.rglob('*')) if source.is_dir() else [source]:
                    if path.is_file():
                        files[f'{target.rstrip("/")}/{path.relative_to(source.parent)}'] = path.read_bytes()
            return files
        plain = staged('plain', 'reader')
        full = staged('full', 'reader+protected+gif-cover+sd-font+overlay')
        self.assertEqual(full, staged('again', 'reader+protected+gif-cover+sd-font+overlay'))
        self.assertEqual(set(full) - set(plain), {'/.fonts/NotoSans/NotoSans_14.cpfont', '/sleep-overlay.bmp'})
        self.assertEqual({n for n in plain if plain[n] != full[n]}, {'/Oracle.epub'})
        self.assertTrue(full['/.fonts/NotoSans/NotoSans_14.cpfont'].startswith(b'CPFONT'))
        self.assertEqual(staged('book', 'reader+book:test_tables')['/Oracle.epub'],
                         (HERE.parent / 'epubs/test_tables.epub').read_bytes())
        whole = staged('image', 'image')['/Image.bmp']
        self.assertEqual(staged('cut', 'image+damaged:Image.bmp')['/Image.bmp'], whole[:len(whole) // 3])
        from io import BytesIO
        from PIL import Image
        for kind, mode in (('gray1', '1'), ('gray8', 'L'), ('graya', 'LA'), ('rgb', 'RGB'), ('rgba', 'RGBA')):
            picture = staged(kind, f'reader+overlay-png:{kind}-40x24')['/sleep-overlay.png']
            with Image.open(BytesIO(picture)) as image:
                image.load()
                self.assertEqual((image.size, image.mode), ((40, 24), mode))
        with self.assertRaisesRegex(ValueError, 'Unknown fixture part'):
            staged('wrong', 'reader+books')

    def test_panel_is_part_of_the_contract(self):
        group = dict(self.group, panel='uc8279d')
        contract = expected_contract(dict(self.suite, groups=[group]), group, 'x3', 0, 0)
        self.assertNotEqual(contract_hash(contract, 'x3'), contract_hash(self.contract, 'x3'))
        self.run['contract'] = contract
        with self.assertRaisesRegex(ValueError, 'Panel changed'):
            validate_recording(self.case, self.run, contract)
        self.run['command'] += PANELS['uc8279d'][1]
        validate_recording(self.case, self.run, contract)

    def test_panel_groups_name_one_supported_board(self):
        groups = [g for g in self.suite['groups'] if 'panel' in g]
        self.assertEqual({g['panel'] for g in groups}, set(PANELS))
        for group in groups:
            self.assertEqual(group['machines'], [PANELS[group['panel']][0]])

    def test_clock_requires_rtc_profile(self):
        cases = declared_cases(self.suite, {'groups': ['clock']})
        self.assertEqual(set(cases), {'x3-o0-d0-clock', 'x3-o0-d1-clock'})
        with self.assertRaisesRegex(ValueError, 'no declared cases'):
            declared_cases(self.suite, {'groups': ['clock'], 'machines': ['x4']})

    def test_optional_font_contract(self):
        font, contract = self.add_optional_font()
        self.assertEqual(contract['inputs']['assets/.fonts/Demo/Demo_14.cpfont'], sha(font))
        self.assertIn({'source': 'assets/.fonts/Demo/Demo_14.cpfont',
                       'destination': '/.fonts/Demo/Demo_14.cpfont', 'sha256': sha(font)}, contract['staged'])
        validate_recording(self.case, self.run, contract)

    def test_optional_font_changed_bytes_rejected(self):
        font, contract = self.add_optional_font()
        font.write_bytes(b'changed font')
        self.run['input_sha256'] = input_files(self.case)
        with self.assertRaisesRegex(ValueError, 'inventory'):
            validate_recording(self.case, self.run, contract)

    def test_optional_font_wrong_directory_rejected(self):
        _, contract = self.add_optional_font()
        self.run['command'][-1] = self.run['command'][-1][:-1] + '/.fonts'
        with self.assertRaisesRegex(ValueError, 'destinations'):
            validate_recording(self.case, self.run, contract)

    def test_valid_contract(self):
        validate_recording(self.case, self.run, self.contract)

    def test_seed_image_matches_contract_and_recorded_source(self):
        image = str(self.case / 'input.img')
        cmd = self.run['command']
        cmd[cmd.index('--put'):] = ['--sd', image]
        log = self.case / 'run/run.jsonl'
        start = json.loads(log.read_text())
        start['card'] = {'source': image}
        log.write_text(json.dumps(start))
        self.run['seed'] = {f['destination']: f['sha256'] for f in self.contract['staged']}
        validate_recording(self.case, self.run, self.contract)
        for changed in [dict(self.run, seed={}), dict(self.run, command=cmd[:-1] + ['other.img']),
                        dict(self.run, command=cmd + ['--put', 'other.txt=/'])]:
            with self.assertRaisesRegex(ValueError, 'Recorded seed'):
                validate_recording(self.case, changed, self.contract)
        start['card']['source'] = 'other.img'
        log.write_text(json.dumps(start))
        with self.assertRaisesRegex(ValueError, 'Recorded seed'):
            validate_recording(self.case, self.run, self.contract)

    def reject_assembly(self):
        meta = {'schema': 2, 'status': 'passed', 'executable_identity': {}, 'artifacts': {}, 'rtc': 'fixed',
                'sleep': 'off', 'turbo': False, 'ghosting': False, 'input_quiet_ms': 200,
                'xtc_fixture_sha256': sha(HERE.parent / 'xtc_diff/generate.py'),
                'harness_sha256': {n: sha(HERE / n) for n in ['fixtures.py', 'fault.py']},
                'host_seconds': 1, 'runs': [self.run]}
        save(self.source / 'manifest.json', meta)
        out = self.root / 'assembled'
        cases = {self.run['name']: (self.group, 'x3', 0, 0)}
        with patch('assemble.declared_cases', return_value=cases), self.assertRaises(ValueError):
            assemble([self.source], out)
        self.assertFalse(out.exists())

    def test_assembly_needs_every_x3_case_and_takes_x4_on_request(self):
        for machines, case in [({}, 'x3-o0-d0-boot'), (dict(machines=['x3', 'x4']), 'x4-o0-d0-boot')]:
            with patch('assemble.json.loads', side_effect=self.manifest(case)), \
                    self.assertRaises(ValueError) as error:
                assemble([self.source], self.root / 'out', **machines)
            self.assertIn('Missing cases', str(error.exception))
            self.assertEqual('x4-' in str(error.exception), bool(machines))
        with patch('assemble.json.loads', side_effect=self.manifest('x4-o0-d0-boot')), \
                self.assertRaisesRegex(ValueError, 'Undeclared case for --machines x3: x4-o0-d0-boot'):
            assemble([self.source], self.root / 'out')

    def manifest(self, name):
        suite = json.loads((HERE / 'screens.json').read_text())
        save(self.source / 'manifest.json', {})
        return [suite, {'schema': 2, 'status': 'passed', 'executable_identity': {}, 'artifacts': {}, 'rtc': 'fixed',
                        'sleep': 'off', 'turbo': False, 'ghosting': False, 'input_quiet_ms': 200,
                        'xtc_fixture_sha256': sha(HERE.parent / 'xtc_diff/generate.py'),
                        'harness_sha256': {n: sha(HERE / n) for n in ['fixtures.py', 'fault.py']},
                        'host_seconds': 1, 'runs': [{'name': name}]}]

    def test_empty_custom_sleep_fixture_rejected_by_assembly(self):
        self.run['contract'] = dict(self.contract, fixture='empty')
        shutil.rmtree(self.case / 'assets')
        prepare(self.case, 'empty')
        self.run['input_sha256'] = input_files(self.case)
        self.reject_assembly()

    def test_legacy_empty_fixture_rejected(self):
        shutil.rmtree(self.case / 'assets')
        prepare(self.case, 'empty')
        self.run['input_sha256'] = input_files(self.case)
        with self.assertRaisesRegex(ValueError, 'inventory'):
            validate_recording(self.case, self.run, self.contract, legacy=True)

    def test_extra_config_rejected(self):
        save(self.case / 'config/extra.json', {})
        self.run['input_sha256'] = input_files(self.case)
        self.reject_assembly()

    def test_removed_config_rejected(self):
        (self.case / 'config/state.json').unlink()
        self.run['input_sha256'] = input_files(self.case)
        self.reject_assembly()

    def test_changed_destination_rejected(self):
        self.run['command'][-1] += 'wrong-directory'
        self.reject_assembly()

    def test_recorded_destination_rejected(self):
        path = self.case / 'run/run.jsonl'
        start = json.loads(path.read_text())
        start['card']['staged'][-1]['card_dir'] = '/wrong-directory'
        save(path, start)
        self.reject_assembly()

    def test_dropped_press_rejected(self):
        group = next(g for g in self.suite['groups'] if g['id'] == 'reader')
        contract = expected_contract(self.suite, group, 'x3', 0, 0)
        steps = contract['steps'].copy()
        # This confirm opens the reader menu after the reader page settles.
        index = steps.index('mark:before-reader-menu')
        steps.pop(steps.index('press:confirm', index))
        with tempfile.TemporaryDirectory() as tmp:
            case = Path(tmp)
            (case / 'config').mkdir()
            for name, value in contract['configs'].items():
                save(case / 'config' / name, value)
            prepare(case, contract['fixture'])
            (case / 'steps.txt').write_text('\n'.join(steps) + '\n')
            run = dict(self.run, contract=contract, input_sha256=input_files(case), script_sha256=sha(case / 'steps.txt'))
            with self.assertRaisesRegex(ValueError, 'Navigation'):
                validate_recording(case, run, contract)

    def test_relocated_contract(self):
        target = self.root / 'moved'
        shutil.copytree(self.case, target)
        shutil.rmtree(self.source)
        validate_recording(target, self.run, self.contract)

    def test_observation_script_preserves_the_portable_steps(self):
        from themes import instrument

        self.contract['theme'] = 1
        self.run['theme_probe'] = {'stored': '0x10', 'metrics': '0x20'}
        observed = self.case / 'observed.txt'
        self.run['command'] += ['--script', str(observed)]
        steps = list(instrument(self.contract['steps'], self.run['theme_probe']))
        observed.write_text('\n'.join(steps) + '\n')
        validate_recording(self.case, self.run, self.contract)
        observed.write_text(observed.read_text().replace('/1bx 0x10', '/1bx 0x11'))
        with self.assertRaisesRegex(ValueError, 'Observation script changed'):
            validate_recording(self.case, self.run, self.contract)

    def test_contract_hash_is_stable_and_covers_every_input(self):
        base = contract_hash(self.contract, 'x3')
        self.assertEqual(base, contract_hash(json.loads(json.dumps(self.contract)), 'x3'))
        self.assertEqual(base, contract_hash(expected_contract(self.suite, self.group, 'x3', 0, 0), 'x3'))
        seen = {base, contract_hash(self.contract, 'x4')}
        for machine, orientation, dark in [('x3', 1, 0), ('x3', 0, 1)]:
            seen.add(contract_hash(expected_contract(self.suite, self.group, machine, orientation, dark), machine))
        for key, value in [('steps', self.contract['steps'][:-1]), ('input_quiet_ms', 0), ('theme', 1),
                           ('boot', True), ('fault', 'boot-exit'), ('staged', []), ('inputs', {}), ('screens', [])]:
            seen.add(contract_hash(dict(self.contract, **{key: value}), 'x3'))
        self.assertEqual(len(seen), 12)
        with patch('contracts.pacing', return_value={'settle_ms': 200}):
            self.assertNotEqual(contract_hash(self.contract, 'x3'), base)

    def test_changed_pacing_rejected(self):
        path = self.case / 'run/run.jsonl'
        start = json.loads(path.read_text())
        start['pacing']['key_hold_ms'] = 10
        save(path, start)
        self.reject_assembly()


class StartTests(unittest.TestCase):
    def setUp(self):
        self.suite = json.loads((HERE / 'screens.json').read_text())

    def test_start_waits_for_the_event(self):
        idle = r'wait-log:Going to low-power mode|\[MEM\] Free'
        for group in self.suite['groups']:
            steps, watched = steps_for(group, 'x3'), steps_for(group, 'x3', watch=True)
            if group.get('boot'):
                self.assertEqual(steps, watched)
                continue
            self.assertEqual(watched[0], 'ready')
            count = 2 if group.get('awake') else 3
            self.assertEqual(steps[:count], ['wait-log:Exiting activity: Boot', idle, 'wait-quiet:1'][::2 if count == 2 else 1])
            self.assertEqual(steps[count:], watched[1:])
            self.assertNotIn('ready', steps)

    def test_every_starting_card_keeps_one_watched_case_per_board(self):
        cards, watched = set(), []
        for name, (group, machine, orientation, dark) in declared_cases(self.suite).items():
            if group.get('boot'):
                self.assertFalse(watches_start(self.suite, group, orientation, dark))
                continue
            card = group.get('fixture', 'empty').split('+')[0], group.get('panel', ''), machine
            if watches_start(self.suite, group, orientation, dark):
                self.assertTrue(name.startswith(machine + '-o0-d0-'))
                self.assertEqual(expected_contract(self.suite, group, machine, 0, 0)['steps'][0], 'ready')
                watched.append(card)
            cards.add(card)
        self.assertEqual(sorted(watched), sorted(cards))

    def test_idle_screen_in_an_awake_group_fails(self):
        idle, report = ({'line': line} for line in ['[5764] [DBG] [PWR] Going to low-power mode',
                                                    '[10008] [INF] [MEM] Free: 1 bytes'])
        check_awake([report, idle], 'busy')
        with self.assertRaisesRegex(RuntimeError, 'awake'):
            check_awake([idle, report], 'idle')


class SelectionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.selection = {'machines': ['x3'], 'orientations': [0], 'dark': [0], 'groups': ['home-theme-0']}
        self.a, self.b = self.root / 'a', self.root / 'b'
        for root in [self.a, self.b]:
            root.mkdir()
            Image.new('RGB', (3, 2), 'white').save(root / 'home.png')
            self.screen = {'id': 'home-theme-0', 'image': 'home.png', 'png_sha256': sha(root / 'home.png'),
                           'activity_expected': 'Home', 'activity_observed': 'Home', 'panel_refreshes': 0,
                           'refresh_requests': [], 'controller_refreshes': [],
                           'startup': {'refresh_requests': ['fast'], 'controller_refreshes': ['wave'], 'panel_refreshes': 4}}
            self.meta = {'schema': 2, 'status': 'passed', 'executable_identity': {'cli_sha256': 'one', 'qemu_sha256': 'two'},
                         'runs': [{'name': 'x3-o0-d0-home-theme-0', 'exit_code': 0, 'screens': [self.screen]}]}
            second = dict(self.screen, id='home-theme-0-next')
            second.pop('startup')
            self.meta['runs'][0]['screens'].append(second)
            save(root / 'manifest.json', self.meta)

    def test_selected_match_and_unselected_difference(self):
        extra = copy.deepcopy(self.meta['runs'][0]); extra['name'] = 'x4-o0-d0-home-theme-0'
        self.meta['runs'].append(extra)
        save(self.a / 'manifest.json', self.meta)
        self.assertTrue(compare(self.a, self.b, self.selection)['passed'])
        with self.assertRaisesRegex(ValueError, 'Screen sets differ'):
            compare(self.a, self.b)

    def test_selected_theme_requires_observations_and_all_variants(self):
        run = self.meta['runs'][0]
        run['name'] += '-t0'
        run['contract'] = {'theme': 0}
        selected = dict(self.selection, themes=[0])
        for screen in run['screens']:
            screen.update(theme={'stored': 0, 'installed': 0}, theme_trace=[])
        for path in [self.a, self.b]:
            save(path / 'manifest.json', self.meta)
        self.assertTrue(compare(self.a, self.b, selected)['passed'])
        with self.assertRaisesRegex(ValueError, 'Incomplete selected'):
            compare(self.a, self.b, dict(selected, themes=[0, 1]))
        del self.screen['theme_trace']
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'Missing theme observation'):
            compare(self.a, self.b, selected)

    def test_missing_selected_case(self):
        self.meta['runs'] = []
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'Incomplete selected'):
            compare(self.a, self.b, self.selection)

    def test_selection_without_machines_needs_x3_and_each_recorded_x4_case(self):
        groups = {k: v for k, v in self.selection.items() if k != 'machines'}
        self.assertTrue(compare(self.a, self.b, groups)['passed'])
        # X4 on one side is never dropped without a word.
        both = copy.deepcopy(self.meta)
        both['runs'].append(dict(copy.deepcopy(self.meta['runs'][0]), name='x4-o0-d0-home-theme-0'))
        save(self.a / 'manifest.json', both)
        with self.assertRaisesRegex(ValueError, 'Incomplete selected.*x4-o0-d0-home-theme-0'):
            compare(self.a, self.b, groups)
        self.assertTrue(compare(self.a, self.b, self.selection)['passed'])
        save(self.b / 'manifest.json', both)
        self.assertEqual(compare(self.a, self.b, groups)['screens'], 4)
        # X4 alone does not stand for X3.
        for root in (self.a, self.b):
            save(root / 'manifest.json', dict(both, runs=both['runs'][1:]))
        with self.assertRaisesRegex(ValueError, 'Incomplete selected.*x3-o0-d0-home-theme-0'):
            compare(self.a, self.b, groups)

    def test_unknown_selection(self):
        with self.assertRaisesRegex(ValueError, 'Invalid selection'):
            compare(self.a, self.b, {'groups': ['typo']})

    def test_screenshot_mismatch_with_identical_panel(self):
        self.screen['screenshot_sha256'] = '0' * 64
        save(self.a / 'manifest.json', self.meta)
        self.screen['screenshot_sha256'] = '1' * 64
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'Screenshot file mismatch'):
            compare(self.a, self.b, self.selection)

    def test_startup_home_mode_change(self):
        self.screen['startup']['refresh_requests'] = ['full']
        save(self.b / 'manifest.json', self.meta)
        self.assertFalse(compare(self.a, self.b)['passed'])

    def test_startup_count_change(self):
        self.screen['startup']['panel_refreshes'] += 1
        save(self.b / 'manifest.json', self.meta)
        self.assertFalse(compare(self.a, self.b)['passed'])

    def test_startup_controller_change(self):
        self.screen['startup']['controller_refreshes'] = ['other']
        save(self.b / 'manifest.json', self.meta)
        self.assertFalse(compare(self.a, self.b)['passed'])

    def test_missing_selected_screen(self):
        self.meta['runs'][0]['screens'].pop()
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'Incomplete selected'):
            compare(self.a, self.b, self.selection)

    def test_missing_startup(self):
        del self.screen['startup']
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'Missing startup'):
            compare(self.a, self.b)

    def test_executable_location_is_provenance(self):
        self.meta['emulator'] = {'cli': '/different/path', 'qemu': '/another/path'}
        save(self.b / 'manifest.json', self.meta)
        self.assertTrue(compare(self.a, self.b)['passed'])

    def test_executable_digest_must_match(self):
        self.meta['executable_identity']['cli_sha256'] = 'different'
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'executable_identity'):
            compare(self.a, self.b)

    def test_release_identity_must_match(self):
        emulator = {'release_version': '1.2.3', 'rom_sha256': 'rom', 'heap_plugin_sha256': 'heap'}
        self.meta['emulator'] = emulator
        save(self.a / 'manifest.json', self.meta)
        for key in emulator:
            with self.subTest(key=key):
                self.meta['emulator'] = dict(emulator, **{key: 'changed'})
                save(self.b / 'manifest.json', self.meta)
                with self.assertRaisesRegex(ValueError, f'Incompatible emulator identities: {key}'):
                    compare(self.a, self.b)

    def test_wire_source_and_qemu_headers_decide_the_recording(self):
        emulator = dict(release_version='1.2.3', wire_source_sha256='a' * 64,
                        wire_qemu_headers_sha256='b' * 64, wire_plugin_sha256='c' * 64)
        self.meta['emulator'] = emulator
        save(self.a / 'manifest.json', self.meta)
        self.meta['emulator'] = dict(emulator, wire_plugin_sha256='d' * 64, wire_host_headers_sha256='e' * 64)
        save(self.b / 'manifest.json', self.meta)
        self.assertTrue(compare(self.a, self.b)['passed'])
        for key in ('wire_source_sha256', 'wire_qemu_headers_sha256'):
            with self.subTest(key=key):
                self.meta['emulator'] = dict(emulator, **{key: 'f' * 64})
                save(self.b / 'manifest.json', self.meta)
                with self.assertRaisesRegex(ValueError, 'wire plugin'):
                    compare(self.a, self.b)
                del self.meta['emulator'][key]
                save(self.b / 'manifest.json', self.meta)
                with self.assertRaisesRegex(ValueError, 'Incomplete wire'):
                    compare(self.a, self.b)

    def test_unknown_legacy_wire_needs_identical_binary(self):
        self.meta['emulator'] = dict(release_version='0.12.0', wire_plugin_sha256='a' * 64)
        for root in (self.a, self.b):
            save(root / 'manifest.json', self.meta)
        self.assertTrue(compare(self.a, self.b)['passed'])
        self.meta['emulator']['wire_plugin_sha256'] = 'b' * 64
        save(self.b / 'manifest.json', self.meta)
        with self.assertRaisesRegex(ValueError, 'wire plugin'):
            compare(self.a, self.b)

    def test_identity_excludes_paths(self):
        identity = {'cli': '/one', 'qemu': '/two', 'cli_sha256': 'a', 'qemu_sha256': 'b',
                    'cli_version': '1', 'qemu_version': '2'}
        moved = dict(identity, cli='/moved/one', qemu='/moved/two')
        self.assertEqual(executable_identity(identity), executable_identity(moved))


if __name__ == '__main__':
    unittest.main()
