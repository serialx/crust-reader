"""Recording contracts shared by capture, migration, assembly and selection."""
import hashlib
import json
import tempfile
from pathlib import Path, PurePosixPath

from capture import HERE, PANELS, RTC, gauge_args, pacing, records, sha, steps_for, watches_start
from fixtures import prepare
import themes


def executable_identity(identity):
    return {key: identity[key] for key in
            ['cli_sha256', 'cli_version', 'qemu_sha256', 'qemu_version']}


def declared_cases(suite, selection=None):
    selection = selection or {}
    choices = {'machines': ['x3', 'x4'], 'orientations': list(range(4)), 'dark': [0, 1],
               'themes': list(range(5)), 'groups': [g['id'] for g in suite['groups']]}
    for key, values in selection.items():
        if key not in choices or not values or not set(values).issubset(choices[key]):
            raise ValueError(f'Invalid selection: {key}={values}')
        choices[key] = values
    result = {}
    for machine in choices['machines']:
        for orientation in choices['orientations']:
            for dark in choices['dark']:
                for group in themes.variants(suite, selection.get('themes')):
                    if group['id'] not in choices['groups'] or machine not in group.get('machines', ['x3', 'x4']):
                        continue
                    if orientation and not group.get('rotates'):
                        continue
                    result[themes.case_name(group, machine, orientation, dark)] = (group, machine, orientation, dark)
    if not result:
        raise ValueError('Selection contains no declared cases')
    return result


def input_files(case):
    return {str(p.relative_to(case)): sha(p) for folder in ['config', 'assets']
            for p in sorted((case / folder).rglob('*')) if p.is_file()}


def staged_files(case, puts):
    staged = []
    for source, target in puts:
        source = Path(source)
        paths = sorted(source.rglob('*')) if source.is_dir() else [source]
        for path in paths:
            if path.is_file():
                suffix = path.relative_to(source.parent)
                destination = str(PurePosixPath(target) / suffix.as_posix())
                staged.append({'source': str(path.relative_to(case)), 'destination': destination, 'sha256': sha(path)})
    return staged


def expected_contract(suite, group, machine, orientation, dark, font_files=None):
    settings = dict(suite['settings'], orientation=orientation, screenInverted=dark)
    settings.update(group.get('settings', {}))
    configs = {'settings.json': settings, 'state.json': {'showBootScreen': True}, **group.get('config_files', {})}
    with tempfile.TemporaryDirectory() as tmp:
        case = Path(tmp)
        (case / 'config').mkdir()
        for name, contents in configs.items():
            (case / 'config' / name).write_text(json.dumps(contents, indent=2) + '\n')
        assets = prepare(case, group.get('fixture', 'empty'))
        puts = [(p, '/.crosspoint') for p in sorted((case / 'config').iterdir())] + assets
        contract = {'fixture': group.get('fixture', 'empty'), 'configs': configs,
                'inputs': input_files(case), 'staged': staged_files(case, puts),
                'steps': steps_for(group, machine, watches_start(suite, group, orientation, dark)),
                'input_quiet_ms': group.get('input_quiet_ms', 200),
                'boot': group.get('boot', False), 'fault': group.get('fault'),
                'screens': [{'id': s['id'], 'activity': s['activity']} for s in group['screens']
                            if machine in s.get('machines', ['x3', 'x4'])]}

    if themes.initial(group) is not None:
        contract['theme'] = themes.initial(group)
    if 'gauge' in group:
        if machine != 'x3':
            raise ValueError('The BQ27220 fixture requires X3')
        contract['gauge'] = group['gauge']
    if 'panel' in group:
        contract['panel'] = group['panel']

    for name, digest in sorted((font_files or {}).items()):
        path = PurePosixPath(name)
        if path.is_absolute() or not path.parts or any(part.startswith('.') for part in path.parts):
            raise ValueError(f'Invalid staged font path: {name}')
        source = 'assets/.fonts/' + name
        contract['inputs'][source] = digest
        contract['staged'].append({'source': source, 'destination': '/.fonts/' + name, 'sha256': digest})
    return contract


def contract_hash(contract, machine):
    """Key for one case: every declared input of its run, without paths, times or build addresses.

    It leaves out the firmware, the emulator, and the harness code. A store must
    key those separately (executable_identity and harness_sha256 in the manifest).
    """
    boot, quiet = contract['boot'], contract['input_quiet_ms']
    value = {'schema': 1, 'machine': machine, 'rtc': RTC, 'pacing': pacing(boot, quiet), 'contract': contract}
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def validate_recording(case, run, expected, legacy=False):
    if not legacy and run.get('contract') != expected:
        raise ValueError(f'Recording contract changed: {run["name"]}')
    if input_files(case) != expected['inputs'] or run['input_sha256'] != expected['inputs']:
        raise ValueError(f'Fixture/config inventory changed: {run["name"]}')
    script = '\n'.join(expected['steps']) + '\n'
    if (case / 'steps.txt').read_text() != script or sha(case / 'steps.txt') != run['script_sha256']:
        raise ValueError(f'Navigation changed: {run["name"]}')
    cmd = run['command']
    actual = [item for i, arg in enumerate(cmd) if arg.startswith('--qemu-arg=bq27220.')
              for item in cmd[i - 1:i + 1]]
    if actual != gauge_args(expected.get('gauge')):
        raise ValueError(f'Gauge changed: {run["name"]}')
    extra = PANELS[expected['panel']][1] if 'panel' in expected else []
    if any(arg not in cmd for arg in extra) or (not extra and '--panel' in cmd):
        raise ValueError(f'Panel changed: {run["name"]}')
    if cmd[cmd.index('--input-quiet') + 1] != str(expected['input_quiet_ms']):
        raise ValueError(f'Input pacing changed: {run["name"]}')
    # Historical absolute paths are provenance; map their case-relative suffixes.
    original_case = Path(cmd[cmd.index('--out') + 1]).parent
    if 'theme' in expected:
        observed = '\n'.join(themes.instrument(expected['steps'], run['theme_probe'])) + '\n'
        if (Path(cmd[cmd.index('--script') + 1]) != original_case / 'observed.txt'
                or (case / 'observed.txt').read_text() != observed):
            raise ValueError(f'Observation script changed: {run["name"]}')
    start = records(case / 'run/run.jsonl')[0]
    if '--sd' in cmd:
        image = str(original_case / 'input.img')
        files = {f['destination']: f['sha256'] for f in expected['staged']}
        if (cmd[cmd.index('--sd') + 1] != image or start['card']['source'] != image
                or '--put' in cmd or start['card'].get('staged') or run.get('seed') != files):
            raise ValueError(f'Recorded seed changed: {run["name"]}')
    else:
        validate_puts(case, run, expected, original_case, start)
    if start['pacing'] != pacing(expected['boot'], expected['input_quiet_ms']):
        raise ValueError(f'Recorded pacing changed: {run["name"]}')


def validate_puts(case, run, expected, original_case, start):
    # Older recordings staged their inputs with the run command.
    cmd = run['command']
    puts = []
    for i, arg in enumerate(cmd):
        if arg == '--put':
            source, target = cmd[i + 1].rsplit('=', 1)
            puts.append((case / Path(source).relative_to(original_case), target))
    if staged_files(case, puts) != expected['staged']:
        raise ValueError(f'Staged destinations changed: {run["name"]}')
    actual_puts = [(case / Path(p['host']).relative_to(original_case), p['card_dir'])
                   for p in start['card']['staged']]
    if staged_files(case, actual_puts) != expected['staged']:
        raise ValueError(f'Recorded staging changed: {run["name"]}')


def case_directory(root, run):
    path = Path(run['artifact_dir'])
    if path.is_absolute():
        raise ValueError('Case artifact directory must be relative to manifest')
    return (root / path).resolve()
