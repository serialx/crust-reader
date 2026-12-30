"""Check the order as well as the frozen bytes, including one refusal at a time."""
from hashlib import sha256
from pathlib import Path
import subprocess
import sys
import tempfile

from cases import NAMES, manifest
from stage import build, HERE


def check(events):
    """Rows retain two allocation identities. A bank replacement invalidates neither model nor input."""
    depth = render = model = 0
    edge = lent = replaying = transferred = False
    expected = bank = 0
    banks = state = live = None
    held = {}
    for line in events:
        name, *args = line.split()
        if name == 'alloc':
            held[args[0]] = args[1]
        elif name in ('free', 'refused'):
            held.pop(args[0])
        elif name == 'measure':
            assert lent and depth, 'measurement outside loan'
        elif name == 'render':
            assert not depth and not model and render != int(args[0]), 'render order'
            render = int(args[0])
        elif name == 'model':
            assert model != int(args[0]), 'model order'
            model = int(args[0])
        elif name == 'lock':
            depth += 1
            assert depth == int(args[0]) and not model, 'lock order'
        elif name == 'unlock':
            assert depth == int(args[0]) and not model, 'unlock order'
            assert not lent and not replaying, 'unlock while borrowed'
            depth -= 1
        elif name == 'sample':
            assert render and depth and not model
            state = args
            expected = 71 if args[0] == '2' else 20
            transferred = False
        elif name == 'lend':
            assert depth and not lent
            lent = True
        elif name == 'unlend':
            assert depth and (lent or replaying)
            lent = replaying = False
        elif name == 'edge':
            edge = True
            expected = 128
        elif name == 'edge-end':
            edge = False
        elif name == 'reserve':
            assert depth and (lent or edge) and int(args[0]) == expected, 'unexpected reserve'
            expected = 129 if edge else 0
        elif name == 'bank':
            success, capacity, old, new = map(int, args)
            assert old == bank and capacity <= 128 and (success or old == new)
            bank = new
        elif name == 'build' and args[0] == '2':
            expected = int(args[1]) + 16
        elif name == 'loan' and args[0] == '1':
            assert depth and render
            replaying = True
            current = args[1] == '1'
        elif name == 'current':
            assert replaying and current
        elif name == 'consume':
            assert render and depth and (current if replaying else lent)
            assert int(args[0]) == bank and held[args[0]] == 'commands', 'bank replaced'
        elif name == 'banks':
            banks = args
        elif name == 'row-banks':
            assert depth and args == banks and all(i in held for i in args), 'row survived resize'
        elif name == 'live':
            live = args
        elif name == 'publish':
            assert model and depth and not lent
            assert int(args[0]) == int(args[1]) == (live == state), 'stale publish'
        elif name in ('window', 'transfer'):
            assert not depth and render and not lent and not model
            transferred = True
        elif name == 'shown':
            assert transferred and int(args[1]) == bank and not depth
            transferred = False
        elif name == 'exit-ready':
            assert args[0] == '0' and model
        elif name == 'abort':
            return
    assert not (render or depth or model or lent or replaying or held), 'unfinished trace'


def fingerprint(events):
    """Map host-only allocation IDs to acquisition order and preserve all other events.

    The trace includes every string allocation. libc++ and libstdc++ have
    different short-string limits, so the cross-host digest uses the actual
    text bytes and checks those terminal refusals separately.
    """
    canvas, command, string, item = map(int, events[0].split()[1:])
    sizes = dict(canvas=canvas, commands=command, rowLabels_=string, rowItems_=item)
    ids = {'0': '0'}
    addresses = {'bank': (2, 3), 'banks': (0, 1), 'row-banks': (0, 1),
                 'consume': (0,), 'shown': (1,), 'free': (0,), 'refused': (0,)}
    digest = sha256()
    # A zero-file new[] requested a single byte from malloc on C3.
    for line in events[1:]:
        kind, *fields = line.split()
        if kind == 'alloc' and fields[1:3] == ['files','1']:
            fields[2] = '0'
        if kind == 'alloc':
            i, site, n, checked = fields
            if site.startswith('string:'):
                continue
            ids[i] = str(len(ids))
            count, extra = divmod(int(n), sizes.get(site, 1))
            assert not extra
            fields = [ids[i], site, str(count), checked]
        elif kind == 'free' and fields[0] not in ids:
            continue
        elif kind == 'end':
            fields = []
        else:
            for index in addresses.get(kind, ()):
                fields[index] = ids[fields[index]]
        digest.update((' '.join([kind, *fields]) + '\n').encode())
    return digest.hexdigest()


def run(exe, case, fail=0, terminal=False, save=None):
    result = subprocess.run([exe, case, str(fail)], input=manifest(case), capture_output=True, timeout=10)
    assert result.returncode == (86 if terminal else 0), (case, fail, result.returncode, result.stderr[:500])
    if save:
        (save / f'{case}-{fail}.trace').write_bytes(result.stdout)
    events = result.stdout.decode().splitlines()
    if fail:
        assert events.count(f'refused {fail}') == 1
    if terminal:
        _, request, site, _, checked = events[-3].split()
        assert request == str(fail) and checked == '0'
        assert events[-2:] == [f'refused {fail}', f'abort {fail} {site} PANIC (exception/abort) '
                               'abort() was called at PC 0x... on core 0']
    else:
        assert events[-1].startswith('end ')
    try:
        check(events)
    except Exception:
        print(case, fail, events[-15:], file=sys.stderr)
        raise
    return events


def font_progress(exe):
    # FontDownloadActivity.cpp:618,656,679–684,817–848. Waits are unthrottled.
    start = ['wait 1 0 0', 'wait 4 0 0', 'wait 4 0 0']
    paint = 'request 1 0 0'
    first = [paint, 'block 1 6000 0']
    expected = {
        'paced': ['block 1 4999 0', paint, 'block 2 5000 0',
                  'wait 4 0 0', 'block 3 5001 0', 'block 4 9999 0',
                  paint, 'block 5 10000 0', 'wait 5 5 0'],
        'wrapped': [paint, 'block 1 -1001 0', 'block 2 3998 0',
                    paint, 'block 3 3999 0', 'wait 5 3 0'],
        'back': first + ['block 2 6001 1', 'wait 3 2 0'],
        'home': first + ['block 2 6001 1', 'home 0 0 0', 'wait 4 2 0'],
        'failed': first + ['block 2 6001 0', 'wait 6 2 0'],
    }
    for case, tail in expected.items():
        events = run(exe, case)
        actual = [e for e in events if e.startswith(('block ', 'request ', 'home ', 'wait '))]
        assert actual == start + tail, (case, actual)


def font_management(exe):
    listing = 'fetch 0 19 0'
    confirm = 'confirm'
    delete = 'delete 0 ' + b'Installed'.hex()
    expected = {
        'ttf-folder': [listing, confirm],
        'ttf-update-all': [listing, 'fetch 1 10 0', 'status 1 1'],
        'ttf-loose': [listing],
        'delete-loose': [listing, confirm, delete, 'status 0 1'],
        'delete-retry': [listing, confirm, delete, listing],
    }
    for case, wanted in expected.items():
        events = run(exe, case)
        actual = [confirm if e.startswith('confirm ') else e for e in events
                  if e.startswith(('fetch ', 'confirm ', 'delete ', 'status '))]
        assert actual == wanted, (case, actual)


def mutations(traces):
    def fault(case, mutation, source, replacement):
        text = '\n'.join(traces[case])
        assert source in text, (case, source)
        changed = text.replace(source, replacement, 1).splitlines()
        try:
            check(changed)
            assert fingerprint(changed) == fingerprint(traces[case]), 'different transcript'
        except AssertionError as error:
            print(f'{mutation} rejected ({error})')
            return
        raise AssertionError(f'accepted {mutation}')

    used = next(line for line in traces['resize'] if line.startswith('consume '))
    fault('resize', 'early unlock', used, 'unlock 1\n' + used)
    fault('zero', 'second reserve', 'reserve 71 0', 'reserve 71 0\nreserve 71 0')
    releases = [line for line in traces['bad-fill'] if line.startswith('free ')]
    a, b = releases[1:3]
    fault('bad-fill', 'release order', a + '\n' + b, b + '\n' + a)
    fault('zero', 'All row', 'special 1 -1 0 1', 'special 2 -1 0 1')
    epochs = list(dict.fromkeys(line for line in traces['reload'] if line.startswith('row-banks ')))
    old, new = epochs
    fault('reload', 'row after resize', new, old)
    fault('stale', 'stale publish', 'publish 0 0', 'publish 1 1')


def exercise(exe, save=None):
    traces = {}
    refused = stopped = 0
    records = []
    for case in NAMES:
        base = traces[case] = run(exe, case, save=save)
        outcomes = sha256()
        for index, line in enumerate(base):
            if not line.startswith('alloc '):
                continue
            _, i, site, size, checked = line.split()
            terminal = checked == '0'
            events = run(exe, case, int(i), terminal, save)
            assert events[:index+1] == base[:index+1], (case, i, site, size)
            assert events[index+1] == f'refused {i}'
            if terminal:
                stopped += 1
            else:
                refused += 1
                outcomes.update(fingerprint(events).encode())
        records.append(f'{case} {fingerprint(base)} {outcomes.hexdigest()}')
    mutations(traces)
    print(f'{len(traces)} scenarios, {refused} checked refusals, {stopped} native abort sites')
    return records


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        exe = build(Path(folder), Path(sys.argv[1]).resolve().parent / 'deps')
        font_progress(exe)
        font_management(exe)
        actual = exercise(exe, Path(sys.argv[2]) if len(sys.argv) > 2 else None)
    expected = (HERE / 'j5h.golden').read_text().splitlines()
    for old, new in zip(expected, actual, strict=True):
        if old != new:
            raise SystemExit(f'update trace changed\nJ5H {old}\nnow {new}')
