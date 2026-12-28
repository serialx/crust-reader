#!/usr/bin/env python3
"""Capture supplement cases ("lane cases") on one build, or compare two such captures. See README.md.

lanes.py run --repo CHECKOUT --ui BUILD --sleep BUILD --loop BUILD --out OUT [--records DIR] [CASE...]
lanes.py compare PARENT_OUT CANDIDATE_OUT

Without CASE it takes all cases of test/ui_screens/lane_set.json. It exits 1 when a case fails or differs.
"""
import argparse, concurrent.futures, fcntl, json, os, queue, re, shutil, subprocess, sys, threading, time, traceback
from collections import defaultdict
from pathlib import Path

KIT = Path(__file__).resolve().parent
# The last harness whose step lists always start with `ready`, as the kit scripts expect. Both sides use it.
HARNESS = '5cd7c1d08'
SERIAL = {'clock', 'plugin', 'complete', 'web'}  # these use fixed host ports
HOOK = '''import atexit, json, os, subprocess, uuid
from pathlib import Path
runs = []
class Popen(subprocess.Popen):
    def __init__(self, args, *rest, **kwargs):
        if isinstance(args, list) and args[1:2] == ['run'] and '--out' in args:
            out = Path(str(args[args.index('--out') + 1])).resolve()
            marks = out.with_name(out.name + '.coverage')
            args = args + ['--qemu-arg=-plugin', f"--qemu-arg={os.environ['LANE_PLUGIN']},out={marks}"]
            runs.append([str(Path(str(args[2])).resolve()), str(marks)])
        super().__init__(args, *rest, **kwargs)
if 'LANE_PLUGIN' in os.environ:
    subprocess.Popen = Popen
    atexit.register(lambda: runs and Path(os.environ['LANE_RUNS'], uuid.uuid4().hex + '.json').write_text(json.dumps(runs)))
'''


def kit_name(case):
    """Lane and case name that the kit scripts use for a selector ID."""
    family, name = case.split('/')
    machine, o, d, key = (name.split('-', 3) + [''] * 4)[:4]
    if family == 'sleep':
        return 'cold', name
    if family == 'return':
        return 'returns', name
    if family in ('wake', 'park', 'custom', 'update'):
        return family, f'{machine}-{d[1:]}-{key}'
    if family == 'opds':
        return family, f'{key}-{machine}-{d}'
    if family == 'clock':
        return family, f'{machine}-{key}-{o}-{d}'
    if family in ('launch', 'warm', 'plugin', 'complete', 'web', 'rename'):
        return family, name
    raise ValueError(f'No runner in the kit for {case}')


def prepare(args, out):
    """The folder layout that the kit scripts expect around them."""
    kit = out / 'kit'
    shutil.copytree(KIT, kit, ignore=shutil.ignore_patterns('__pycache__', 'lanes.py'))
    for path in [*kit.rglob('*.py')]:
        path.write_text(path.read_text().replace('/tmp/crust/integ39', str(kit)))
    harness = out / 'harness'
    harness.mkdir()
    tar = subprocess.Popen(['git', '-C', args.repo, 'archive', args.harness, 'test', 'scripts'], stdout=subprocess.PIPE)
    subprocess.run(['tar', 'xf', '-', '-C', harness], stdin=tar.stdout, check=True)
    if tar.wait():
        raise ValueError('git archive failed')
    # Keep the pinned navigation harness, but share the live OPDS server
    # and card reader with the standalone book and cancel guards.
    for name in ('opds_download.py', 'opds_download.steps', 'lane_kit/B/E/fat35.py'):
        target = harness / 'test/ui_screens' / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(KIT.parent / name, target)
    (harness / 'platformio.local.ini').write_text((Path(args.repo) / 'platformio.local.ini').read_text())
    (out / 'emu').mkdir()
    (out / 'emu/emulator-identity.json').symlink_to(args.emulator_identity.resolve())
    (out / 'keep').mkdir()
    for path in ('../keep/gdb-wrapper', 'B/E/gdb', 'opds/gdb'):
        # The wrapper finds its Python next to $0, so call it by its real path and not by a link.
        (kit / path).write_text(f'#!/bin/sh\nexec "{args.gdb.resolve()}" "$@"\n')
        (kit / path).chmod(0o755)
    (kit / 'retained').mkdir()
    (kit / 'B/seeds/parent').mkdir(parents=True)
    (kit / 'B/seeds/candidate').symlink_to('parent')
    links = {'retained/ref-ui': args.ui, 'retained/ui': args.ui, 'B/parent-ui': args.ui, 'ref': harness,
             'clock/before/loop': args.loop, 'clock/after/loop': args.loop}
    sleep = out / 'sleep-harness'  # its screens.json gets the sleep groups of B/E/replay.py
    shutil.copytree(harness, sleep)
    # The pinned harness predates the malformed EPUB and the RGBA generator.
    shutil.copyfile(KIT.parent / 'fixtures.py', sleep / 'test/ui_screens/chapter_fixtures.py')
    for side in ('parent', 'candidate'):
        for name in ('test', 'scripts', 'platformio.local.ini'):
            links[f'B/W/{side}/{name}'] = sleep / name
        links[f'B/W/{side}/.pio/build/ui_oracle'] = args.sleep
    for name, target in links.items():
        (kit / name).parent.mkdir(parents=True, exist_ok=True)
        (kit / name).symlink_to(target.resolve())
    done = subprocess.run([sys.executable, '-B', kit / 'B/E/replay.py', '.', args.emulator_identity.resolve(), '.', '--help'],
                          cwd=sleep, stdout=subprocess.DEVNULL)
    if done.returncode or 'sl3-exit' not in (sleep / 'test/ui_screens/screens.json').read_text():
        raise ValueError('The sleep groups are missing')
    (kit / 'hook').mkdir()
    (kit / 'hook/sitecustomize.py').write_text(HOOK)
    return kit, harness


def take_slots(count):
    """Take this many shared emulator slots at once, or none and try again."""
    while True:
        held = []
        for number in range(1, 9):
            handle = open(f'/tmp/crust/emulator.slot{number}', 'a+')
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                held.append(handle)
            except BlockingIOError:
                handle.close()
            if len(held) == count:
                return held
        for handle in held:
            handle.close()
        time.sleep(3)


def run(args):
    out = args.out.resolve()
    out.mkdir(parents=True)
    if args.records:
        args.records = args.records.resolve()
    repo = Path(args.repo).resolve()
    cases = args.cases or list(json.loads((repo / 'test/ui_screens/lane_set.json').read_text())['cases'])
    names = {case: kit_name(case) for case in cases}
    kit, harness = prepare(args, out)
    os.chdir(harness)
    env = {}
    if args.records:
        sys.path.insert(0, str(repo / 'test/ui_screens'))
        import core_set
        env['LANE_PLUGIN'] = str(core_set.build_plugin(json.loads(args.emulator_identity.read_text()), out / 'coverage.so'))
        image, store = core_set.image, core_set.store
        for name in ('core_set', 'capture', 'themes'):  # the kit imports the harness copies
            sys.modules.pop(name, None)
        sys.path.remove(str(repo / 'test/ui_screens'))
    os.environ['REFONLY'] = '1'
    sys.argv = sys.argv[:1]
    sys.path.insert(0, str(kit))
    import pair39
    failed = []
    opds = sorted(c for c in json.loads((repo / 'test/ui_screens/lane_set.json').read_text())['cases'] if c.startswith('opds/'))
    opds += sorted(c for c in cases if c.startswith('opds/') and c not in opds)  # each case has its own port
    results = out / 'results'
    results.mkdir()

    def once(lane, name, base, slot, label, seed=False):
        runs = base.with_name(base.name + '-runs')
        runs.mkdir(parents=True)
        start = time.time()
        # The server port is on the card and in the heap, so it must be the same in each run.
        slot = 1 + opds.index(label) if label in opds else slot
        try:
            result, = pair39.run(lane, name, base, slot, True, dict(env, LANE_RUNS=str(runs)))
            if not seed:
                result['seconds'] = round(time.time() - start)
                result['case'] = label
                (results / (label.replace('/', '+') + '.json')).write_text(json.dumps(result, indent=1))
                if args.records:
                    found = [tuple(r) for f in sorted(runs.glob('*.json')) for r in json.loads(f.read_text())]
                    if not found:
                        raise ValueError('no coverage')
                    for number, (build, marks) in enumerate(found):
                        store(args.records, f'{label}+{number}', Path(marks), image=image(build))
            print(time.strftime('%H:%M:%S'), label, 'seed' if seed else 'ok', f'{time.time() - start:.0f} s', flush=True)
        except Exception:
            failed.append(label)
            (base.parent / 'error').write_text(traceback.format_exc())
            print(time.strftime('%H:%M:%S'), label, 'FAILED', traceback.format_exc().splitlines()[-1][:200], base, flush=True)

    jobs, own = queue.Queue(), defaultdict(list)
    for case, (lane, name) in sorted(names.items(), key=lambda x: x[1][0] not in SERIAL):
        (own['ports'] if lane in SERIAL else jobs.queue).append((case, lane, name))
    if own['ports']:
        jobs.queue.appendleft(own['ports'])

    def worker(slot):
        while True:
            try:
                item = jobs.get_nowait()
            except queue.Empty:
                return
            for case, lane, name in item if isinstance(item, list) else [item]:
                base = out / 'runs' / case.replace('/', '+')
                if lane == 'warm':  # a warm case starts with the cache that its cold case leaves
                    once('cold', name, base / 'parallel', slot, case, seed=True)
                once(lane, name, base / 'run', slot, case)

    held = take_slots(args.jobs)
    try:
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            list(pool.map(worker, range(1, args.jobs + 1)))
    finally:
        for handle in held:
            handle.close()
    print(f'{len(cases) - len(set(failed))} of {len(cases)} cases captured in {results}')
    return bool(failed)


def compare(args):
    sides = [{p.name: json.loads(p.read_text()) for p in (side / 'results').glob('*.json')}
             for side in (args.parent, args.candidate)]
    different = sorted(sides[0].keys() ^ sides[1].keys())
    for name in different:
        print(name[:-5].replace('+', '/'), 'is missing on one side')
    for name in sorted(sides[0].keys() & sides[1].keys()):
        a, b = sides[0][name], sides[1][name]
        for side, result in [('parent', a), ('candidate', b)]:
            for note in result.get('forwarder_notes', []):
                print(side, note)
            for path in result.get('normalized_overlays', []):
                print(side, result['case'], path, 'normalized source FAT time and trailing CRC')
        # A panel duration may move by 2 ms. Heap and clock times are printed and not judged here.
        # `frames` are the in-between pictures that the emulator samples in host time. The panel bytes,
        # refreshes and screenshots are judged.
        fields = [k for k in sorted(a.keys() | b.keys()) if k not in ('timing', 'heap', 'seconds', 'frames', 'forwarder_notes') and a.get(k) != b.get(k)]
        if b['case'] == 'sleep/x3-o0-d0-sl3-reader-index-failed':
            # CrossPoint 2.1.0, decoded pixels after compositing the 96 x 128 RGBA overlay.
            expected = 'de0eb3855950e64fad1004abb7de04d2629339b1345a4ccedb405921c33069b3'
            if b['pixels'] != [['sl3-reader-index-failed', expected]]:
                fields.append('CrossPoint sleep picture')
        if len(a['timing']) != len(b['timing']) or any(abs(x - y) > 2 for x, y in zip(a['timing'], b['timing'])):
            fields.append('duration')
        heap = [f'{x[0]} {y[1] - x[1]:+} {y[2] - x[2]:+} {y[3] - x[3]:+}' for x, y in zip(a['heap'], b['heap']) if x != y]
        print(a['case'], 'DIFFERS ' + ' '.join(fields) if fields else 'equal',
              'heap free/minimum/largest: ' + ', '.join(heap) if heap else '')
        if fields:
            different.append(name)
    print(f'{len(sides[0].keys() & sides[1].keys())} cases compared, {len(different)} differ')
    return bool(different) or not sides[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(required=True)
    p = sub.add_parser('run')
    p.set_defaults(call=run)
    p.add_argument('--repo', default='.')
    for name in ('ui', 'sleep', 'loop', 'out'):
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--records', type=Path, help='also store coverage records for core_set.py')
    p.add_argument('--emulator-identity', type=Path, default='/tmp/crust/emu/emulator-identity.json')
    p.add_argument('--gdb', type=Path, default='/tmp/crust/keep/gdb-wrapper')
    p.add_argument('--harness', default=HARNESS)
    p.add_argument('--jobs', type=int, default=4, choices=range(1, 5))
    p.add_argument('cases', nargs='*')
    p = sub.add_parser('compare')
    p.set_defaults(call=compare)
    p.add_argument('parent', type=Path)
    p.add_argument('candidate', type=Path)
    args = parser.parse_args()
    sys.exit(args.call(args))


if __name__ == '__main__':
    main()
