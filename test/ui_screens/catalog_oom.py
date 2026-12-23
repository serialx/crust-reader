"""Deny Details construction in ui_oracle. Run under the usual emulator slot lock."""
import argparse
import json
from pathlib import Path

from capture import HERE, activity_at, records, save
from fault import run_with_breakpoint
from fixtures import prepare

# Reviewed English "Memory error" frames on the pinned emulator. An
# unrelated error (e.g. reloading the empty OPDS server) must not pass.
MEMORY_ERROR = {
    ('x3', 'opds'): 'a4bd016c76d700969f6381b843cb9e790edb50390afaba1f9d79120a7fe357ef',
    ('x3', 'plugin'): 'e210365a3ca7dd2cd6730f72406eed877cfb04fe287019ccbf26efb54095109c',
    ('x4', 'opds'): '9df6d7753e2578a0902a4d10f9c06369f254e1af9665d8768a8ced7170723735',
    ('x4', 'plugin'): '30f6add9dd65d8a8ffa2e3f69021d6ab74a8d991895aec8d62546a5eb30765b5',
}


def check(args, catalog, deny):
    case = args.out / (catalog if deny else catalog + '-control')
    middle = 'error' if deny else 'details'
    case.mkdir(parents=True)
    suite = json.loads((HERE / 'screens.json').read_text())
    save(case / 'settings.json', dict(suite['settings'], orientation=0, screenInverted=0))
    save(case / 'state.json', {'showBootScreen': True})
    assets = prepare(case, f'entry-{catalog}-browse')
    for name in ('settings.json', 'state.json'):
        assets.append((case / name, '/.crosspoint'))
    opds = catalog == 'opds'
    browser = 'OpdsBookBrowser' if opds else 'PluginCatalog'
    steps = ['ready', 'expect-log:Entering activity: ' + browser, 'wait-quiet:2']
    if opds:
        steps.extend(['press:right', 'wait-quiet:2'])
    for mark, action in [('list', None), (middle, 'confirm'), ('back', 'back')]:
        if action:
            steps.extend(['press:' + action, 'wait-quiet:2'])
        steps.extend(['shot:' + mark, 'heap:' + mark])
    script = case / 'steps.txt'
    script.write_text('\n'.join(steps) + '\n')
    identity = json.loads(args.emulator_identity.read_text())
    cmd = [identity['cli'], 'run', str(args.build), '--machine', args.machine,
           '--qemu', str(Path(identity['qemu']).parent), '--sleep', 'off',
           '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--out', str(case / 'run'), '--script', str(script)]
    for path, target in assets:
        cmd.extend(['--put', str(path) + '=' + target])
    with (case / 'stdout.jsonl').open('w') as stdout, (case / 'stderr.log').open('w') as stderr:
        code = run_with_breakpoint(cmd, args.build, case, stdout, stderr, args.gdb,
                                   catalog + ('-details' if deny else '-control'))
    assert code == 0
    assert ('Denied Details surface' in (case / 'gdb.log').read_text()) == deny
    events = records(case / 'run/run.jsonl')
    console = records(case / 'run/console.jsonl')
    shots = [r for r in events if r.get('step') == 'shot']
    assert [r['name'] for r in shots] == ['list', middle, 'back']
    activities = [activity_at(console, s['t']) for s in shots]
    if deny:
        assert activities == [browser, browser, 'Home' if opds else browser]
        assert len({r['pixels_sha256'] for r in shots}) == 3
        assert shots[1]['pixels_sha256'] == MEMORY_ERROR[args.machine, catalog]
        assert not any('Entering activity: Details' in line['line'] for line in console)
        if opds:
            assert any('OOM: publication details' in line['line'] for line in console)
    else:
        assert activities == [browser, 'Details', browser], activities
    assert sum('Entering activity: Boot' in line['line'] for line in console) == 1
    heaps = [r for r in events if r.get('step') == 'heap']
    assert [r['name'] for r in heaps] == ['list', middle, 'back']
    assert not any(h['corrupt'] for r in heaps for h in r['heaps'])
    print(case.name, [(s['name'], s['pixels_sha256']) for s in shots])
    print([(r['name'], r['free'], r['min_free'], r['largest']) for r in heaps])
    return shots[0]['pixels_sha256']


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ('build', 'emulator-identity', 'gdb', 'out'):
        parser.add_argument('--' + option, type=Path, required=True)
    parser.add_argument('--machine', choices=['x3', 'x4'], required=True)
    args = parser.parse_args()
    for catalog in ('opds', 'plugin'):
        initial = check(args, catalog, False)
        denied = check(args, catalog, True)
        assert denied == initial
