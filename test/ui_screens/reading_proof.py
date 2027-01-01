"""Audit existing batch proofs. Print identifiers, counts and digests only. Never grant a comparison class."""
import argparse
import hashlib
import json
from pathlib import Path
import re

import capture
import opds_download


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def read(path):
    return json.loads(path.read_bytes())


def checked(path, expected):
    require(path.stat().st_size and capture.sha(path) == expected, f'missing or changed {path.name}')


def guest(log, case):
    lines = log.read_text(errors='replace').splitlines()
    for i, line in enumerate(lines, 1):
        if 'failed verification after copy' in line:
            raise ValueError(f'stale flash copy at line {i}')
        if re.search(r'Guru Meditation|assert failed|CORRUPT HEAP|heap corruption|panic.ed|nested model borrow|Memory error', line, re.I):
            raise ValueError(f'guest failure at line {i}')
    activities = re.findall(r'Entering activity: (\w+)', '\n'.join(lines))
    resets = sum(line.startswith('rst:') for line in lines)
    toast = re.fullmatch(r'toast/sleep-crash-(all|failed|refused)-x[34]-[01]', case)
    scripted = re.fullmatch(r'(?:launch/)?x[34]-o0-d[01]-crash|custom/x[34]-o0-d[01]-crash-[78]', case)
    crashes = sum(a in ('Crash', 'SystemCrash') for a in activities)
    require(crashes == int(bool(toast or scripted)), 'unexpected or missing Crash')
    if toast:
        require(activities == ['Boot', 'Crash', 'Sleep'] and resets == 1, 'unexpected toast sequence or reset')
    return dict(crashes=crashes, resets=resets)


def fixture(folder, case, slot, control=None):
    """Only the port field in Host and the authority of an on-card URL can vary."""
    sync = case.startswith('sync/')
    special = case.startswith(('opds/', 'exercise/'))
    require(type(slot) is int and slot > 0, 'missing fixture slot')
    port = opds_download.resolve_port(opds_download.DEFAULT_PORT, slot) if special else (19700 if sync else 19300) + slot
    calls = [] if special else read(folder / ('compared.json' if sync else 'result.json'))['calls']
    hosts = 0
    for call in calls:
        for pair in call['headers']:
            if pair[0].lower() == 'host':
                require(re.fullmatch(r'[^/:\s]+:' + str(port), pair[1]), 'wrong Host port')
                pair[1] = pair[1].rsplit(':', 1)[0] + ':PORT'
                hosts += 1
    names = ('/koreader.json', '/bookmarks/Oracle.json', '/reading_sessions_sync.json') if sync else (
        '/opds.json' if case.startswith('opds/') else '/device.json',)
    files = {}
    for path, checksum in sorted(read(folder / 'all-files.json').items()):
        if not path.endswith(names):
            continue
        candidates = (folder / 'card').glob('[0-9]*') if sync else folder.rglob(Path(path).name)
        source = next((p for p in candidates if p.is_file() and capture.sha(p) == checksum), None)
        if source is None:
            require(control and case.startswith('opds/') and case.endswith('-sign-in'), 'missing final fixture bytes')
            post = read(control / 'post-digest.json')
            val = read(control / 'val.json')
            require(val['case'] == case and val['slot'] == slot and post['raw'] == checksum,
                    'wrong final fixture control')
            require(post['count'] == len(post['positions']) and re.fullmatch('[a-f0-9]{64}', post['normalized']),
                    'incomplete final digest')
            require(post['positions'] == sorted(set(post['positions'])) and all(
                isinstance(p, int) and p >= 0 for p in post['positions']), 'invalid fixture positions')
            files[path] = post['positions'], post['normalized']
            continue
        pattern = re.compile(rb'(https?://[^/\s":]+:)' + str(port).encode() + rb'(?=[/?"#\s]|$)')
        raw = source.read_bytes()
        positions = [m.end() - len(str(port)) for m in pattern.finditer(raw)]
        files[path] = positions, hashlib.sha256(pattern.sub(rb'\1PORT', raw)).hexdigest()
    require(any(pos for pos, _ in files.values()), 'missing final fixture port')
    digest = hashlib.sha256(json.dumps([calls, files], sort_keys=True).encode()).hexdigest()
    return dict(port=port, hosts=hosts, positions=[pos for pos, _ in files.values()], normalized=digest)


def launches(folder, side, key, proof):
    # Older validation readings have only the reviewed per-run image and coverage bindings.
    if proof['proof'] is None:
        return None
    base = folder.resolve().parents[2] / 'inputs' / side
    path = base / (key + '.proof.json')
    checked(path, proof['proof'])
    source = read(path)
    require((source['side'], source['case']) == (side, proof['case']), 'wrong launch identity')
    events = base / (key + '.jsonl')
    checked(events, source['inputs'])
    rows = capture.records(events)
    images = {Path(row['output']).resolve(): row['image'] for row in rows}
    require(len(images) == len(rows) == len(proof['runs']), 'missing or duplicate launch')
    return images


def audit(root, case, side, images, ports, control=None):
    key = case.replace('/', '+')
    proof = read(root / 'proof' / side / (key + '.json'))
    folder = root / side / 'runs' / key
    require(proof['case'] == case and proof['side'] == side and folder.samefile(proof['path']), 'wrong case or side')
    val = read(folder / 'val.json')
    require(val['case'] == case, 'wrong reading')
    manifest = folder / 'manifest.json'
    if manifest.is_file():
        metadata = read(manifest)
        require(metadata['status'] == 'passed', 'incomplete manifest')
        run, = metadata['runs']
        require(run['contract_sha256'] == proof['case_sha'], 'wrong contract')
    else:
        checked(folder / 'val.json', proof['case_sha'])
    launched = launches(folder, side, key, proof)
    logs = {p: guest(p, case) for p in folder.rglob('log.txt')}
    runs = {}
    for trace in folder.rglob('trace.bin'):
        directory = trace.parent
        log = directory / 'log.txt'
        require(log in logs, 'missing guest log')
        events = directory / 'run.jsonl'
        event_hash = capture.sha(events)
        matching = [r for r in proof['runs'] if r['events'] == event_hash]
        require(len(matching) == 1 and event_hash not in runs, 'missing or duplicate event evidence')
        row, = matching
        profile = row['profile']
        require(row['image'] == images[side[0]][profile]['traced'], 'wrong traced image')
        if launched is not None:
            expected = {k: row['image'][k] for k in ('firmware.bin', 'firmware.elf')}
            require(launched.get(directory.resolve()) == expected, 'wrong launch image')
        checked(log, row['log'])
        checked(trace, row['trace'])
        checked(directory.with_suffix('.coverage'), row['coverage'])
        rows = capture.records(events)
        marks = [r for r in rows if r.get('step') == 'heap']
        require(marks and len(marks) == row['marks'] and sum(r.get('step') == 'shot' for r in rows) == row['shots'],
                'missing heap or picture evidence')
        require(all(r.get('ok', True) and not any(h['corrupt'] for h in r['heaps']) for r in marks), 'bad heap')
        runs[event_hash] = dict(logs[log], profile=profile, image=row['image']['firmware.bin'])
    require(runs and len(runs) == len(proof['runs']) == proof['logs'] == len(logs),
            'incomplete trace or log set')
    summary = dict(side=side, case=case, slot=val.get('slot'), runs=list(runs.values()),
                   binding='launch' if launched is not None else 'reviewed proof')
    if (folder / 'refusal').exists() or 'refusal' in val:
        raise ValueError('refused launch, slot ' + str(val.get('slot') or 'unknown'))
    if ports:
        require(case.startswith(('service/', 'sync/', 'opds/', 'exercise/x3-outbox-')), 'no fixture port rule')
        extra = root / control / 'runs' / key if control else None
        summary.update(fixture(folder, case, val.get('slot'), extra))
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root', type=Path)
    parser.add_argument('cases', nargs='+')
    parser.add_argument('--sides', nargs='+', default=['p', 'c'])
    parser.add_argument('--ports', action='store_true', help='require matching fixture evidence after port substitution')
    parser.add_argument('--final-sides', nargs='+', help='matching OPDS sign-in digest controls, in side order')
    args = parser.parse_args()
    if not all(re.fullmatch(r'[pc]\d*', s) for s in args.sides) or len(set(args.sides)) != len(args.sides):
        parser.error('supply distinct batch sides such as p p2 c c2')
    controls = args.final_sides
    if controls and (not args.ports or len(controls) != len(args.sides) or
                     any(not re.fullmatch(s[0] + r'\d+', c) for s, c in zip(args.sides, controls))):
        parser.error('give one matching final control per side with --ports')
    try:
        images = read(args.root / 'images.json')
    except (ValueError, OSError):
        parser.error('missing or invalid batch image index')
    failed = False
    for case in args.cases:
        baseline = None
        seen = set()
        for i, side in enumerate(args.sides):
            try:
                folder = (args.root / side / 'runs' / case.replace('/', '+')).resolve()
                require(folder not in seen, 'repeated reading directory')
                seen.add(folder)
                row = audit(args.root, case, side, images, args.ports, controls[i] if controls else None)
                print(json.dumps(row))
                signature = sorted((r['profile'], r['crashes'], r['resets']) for r in row['runs']), row.get('normalized')
                if baseline is None:
                    baseline = signature
                require(signature == baseline, 'different profiles, resets, crash or fixture evidence')
            except (OSError, ValueError, KeyError, TypeError, IndexError) as error:
                reason = str(error) if type(error) is ValueError else type(error).__name__
                print(f'{case} {side}: review required ({reason})')
                failed = True
    return int(failed)


if __name__ == '__main__':
    raise SystemExit(main())
