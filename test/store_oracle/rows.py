"""Additional owner and reader transcripts. Only counts and positions enter diagnostics."""
from hashlib import sha256
from pathlib import Path
import subprocess
import tempfile
import zlib

from corpus import case, hidden
from ordered import COUNT, EVENT, Difference, OUT, record

PIN = Path(__file__).with_name('rows.xz')
DOMAINS = {'str': (1, 2, 3), 'rust': (6, 7, 8), 'cpp': (4,)}
DONE, COPY, VIEW, SNAPSHOT = 20, 22, 23, 24


def books(n):
    return dict(books=[dict(path=f'/b{i}', title=f'Book {i}', author=f'Writer {i}', coverBmpPath=f'/cache/{i}')
                       for i in range(n)])


def networks(n):
    result = []
    for i in range(n):
        value = bytes([65 + i]) * (64 if not i else i + 1)
        result.append(dict(ssid=f'n{i}', password_obf=hidden(value), password_len=len(value),
                           password_crc32=zlib.crc32(value)))
    return dict(lastConnectedSsid='n0', credentials=result)


def scenarios():
    # The second file replaces the first only on the replace command. Both
    # lists are deliberately nonempty before failures, with distinct rows.
    mixed = networks(13)
    rows = mixed['credentials']
    rows[1]['password_len'] += 1
    rows[2]['password_crc32'] ^= 1
    rows[3] = dict(ssid='n3', password='p' * 65)
    rows[4] = dict(ssid='n4', password='p' * 64)
    rows.insert(5, dict(ssid='n13', password_len=65))
    for store, generate, limit in [('recent', books, 10), ('wifi', networks, 8)]:
        def add(label, ops, n=limit, other=None):
            return store + '-' + label, case(store, generate(n) if n is not None else None, ops,
                                              board='rows', backup=other or {})
        yield add('missing', 'load views', None)
        yield add('empty', 'load views', 0)
        yield add('one', 'load views', 1)
        yield add('limit', 'load views save', limit + 1)
        yield add('reload', 'load replace load views', 1, generate(limit))
        yield add('damaged', 'load replace load views', limit, b'{"invalid":')
        yield add('short', 'load replace load@cut views load views', limit, generate(5))
        yield add('chunk', 'load@chunk views')
        yield add('insert', 'load put views', limit - 1)
        yield add('full', 'load put views')
        yield add('update', 'load put put erase views', 1)
        yield add('rename', 'load save@rename2 views')
    yield 'recent-start', case('recent', books(11), 'boot views', board='rows', backup={})
    yield 'recent-missing-boot', case('recent', None, 'boot', board='rows', backup={})
    yield 'recent-prune', case('recent', dict(books=books(9)['books'] + [books(11)['books'][-1]]),
                               'load prune save views', board='rows', backup={})
    yield 'recent-change', case('recent', books(10), 'load metadata move views', board='rows', backup={})
    yield 'wifi-rewrite', case('wifi', networks(2), 'load replace load views', board='rows', backup=mixed)
    yield 'wifi-rewrite-failed', case('wifi', mixed, 'load@short views load', board='rows', backup={})
    yield 'wifi-last', case('wifi', networks(1), 'load put last views last erase views', board='rows', backup={})


def run(cases, trace='--trace'):
    # As for test_joint, keep the driver's private wire records in memory.
    data = ''.join(line + '\n' for _, line in cases).encode()
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        path = Path(tmp) / 'events'
        output = subprocess.check_output([OUT / 'candidate', trace, path], input=data)
        results = iter(output.splitlines(keepends=True))
        with path.open('rb') as stream:
            for name, line in cases:
                for step, op in enumerate(line.split()[4:]):
                    result = next(results, None)
                    if not result:
                        raise Difference(f'{name} step {step}: missing result')
                    yield name, step, op, record(stream), result
            if stream.read(1) or next(results, None) is not None:
                raise Difference('extra reader record')


def requests(events):
    for e in events:
        for key, kinds in DOMAINS.items():
            if e[0] in kinds:
                yield key, e[1]


def refusals(cases, samples):
    # Use actual positions including those inside readers. End at the faulted
    # command so a fatal native allocation is observable without unwinding.
    for name, line in cases:
        words = line.split()
        for i in range(len(words) - 4):
            events = samples[name, i][0]
            for domain, ordinal in requests(events):
                yield f'{name}:{i}-{domain}{ordinal}', ' '.join(words[:5 + i]) + f'@{domain}{ordinal}'


def capture():
    cases = list(scenarios())
    samples = {}
    for name, step, op, data, result in run(cases):
        events = list(EVENT.iter_unpack(data))
        samples[name, step] = events, result
        yield name, step, op, data, result
    yield from run(list(refusals(cases, samples)))


def pack(data, result):
    return COUNT.pack(len(data) // EVENT.size) + data + sha256(result).digest()


def check(stream, data, result):
    expected = record(stream)
    if expected != data:
        offset = next((i for i, (a, b) in enumerate(zip(expected, data)) if a != b), min(len(expected), len(data)))
        raise Difference(f'event {offset // EVENT.size + 1}')
    if stream.read(32) != sha256(result).digest():
        raise Difference('result')
