"""Judge stock X3 receipts against the published BIN's named observations."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import tempfile
import re

from PIL import Image

import recording as rec
from recording import contracts, receipts
import stored_card

INDEX = rec.HERE / 'crosspoint-2.1.0/index.json'


def pixels(path):
    # Include geometry. Re-encoding a PNG is harmless.
    with Image.open(path) as image:
        return rec.digest(rec.encode(image.size) + image.convert('RGB').tobytes())


def kind(trace):
    # These are controller waveforms, independent of SDK calls and busy times.
    return re.sub(r' (start_ns|busy_ms)=\d+', '', trace)


def refreshes(run, count):
    screens = run['screens']
    windows = {'startup': screens[0]['startup'], **{s['id']: s for s in screens}}
    result = {'total': count}
    for name, window in windows.items():
        modes = [kind(v) for v in window['controller_refreshes']]
        if len(modes) != window['panel_refreshes']:
            raise ValueError(f'{name} incomplete physical refresh window')
        result[name] = modes
    return result


def stable_card(case, run):
    # Only for explicitly listed volatile files. The stock comparison checks
    # the raw sidecar hash, field format and clock bounds before masking.
    with redirect_stdout(io.StringIO()):
        files, pictures = stored_card.compared(case, run)
    return files, [list(p) for p in pictures]


def pixel_caches(files):
    # 29d0100ee invalidated old PNG output. Only the suffix may differ,
    # never the folder, number of files, image stem or packed bytes.
    result = {}
    for path, digest in files.items():
        key = re.sub(r'^(/\.crosspoint/epub_\d+(?:_\d+_\d+)?/img_\d+_\d+)\.px2$', r'\1.pxc', path)
        if key in result:
            raise ValueError(f'duplicate pixel cache {key}')
        result[key] = digest
    return result


def card_changes(index, row, case, run):
    expected = dict(index['files'][i] for i in row['card'])
    actual = run['card_files']
    if expected == actual:
        return
    accepted = row.get('accepted', {}).get('card', {})
    if 'volatile' in accepted:
        stable, photos = stable_card(case, run)
        rules = accepted['volatile']
        if 'screenshots' in rules:
            with redirect_stdout(io.StringIO()):
                expected, original = stored_card.split_screenshots(run['name'], expected)
                actual, _ = stored_card.split_screenshots(run['name'], actual)
            if photos != [list(p) for p in original] and photos != rules['screenshots']:
                yield 'card /screenshots/ prefix, order, count or digest'
        for path, digest in rules.get('fields', {}).items():
            if stable.get(path) == digest:
                actual = {**actual, path: expected[path]}
    if 'pixel_cache' in accepted:
        actual = pixel_caches(actual)
    if 'rename' in accepted:
        # A different FAT date enters the sleep bitmap key on check builds.
        # Compare the bytes at either exact path. Never allow zero or two copies.
        old, new = accepted['rename']
        if new in actual and old not in actual:
            actual = actual.copy()
            actual[old] = actual.pop(new)
    for path in sorted(expected.keys() | actual.keys()):
        if expected.get(path) != actual.get(path) and actual.get(path) != accepted.get('files', {}).get(path, ''):
            yield f'card {path} {expected.get(path)} -> {actual.get(path)}'


def differences(index, row, case, run, count):
    name = run['name']
    shots = row['shots']
    accepted = row.get('accepted', {})
    if [s['id'] for s in run['screens']] != list(shots):
        raise ValueError('named pictures missing, added or reordered')
    for screen in run['screens']:
        sid = screen['id']
        if screen['image'] != f'{name}/run/shots/{sid}.png':
            raise ValueError(f'unexpected picture path for {sid}')
        value = pixels(case / 'run/shots' / (sid + '.png'))
        if value != shots[sid][0] and value != accepted.get('shots', {}).get(sid, {}).get('pixels'):
            yield f'picture {sid} {shots[sid][0]} -> {value}'
    for window, modes in refreshes(run, count).items():
        expected = row['refresh'][window]
        if window != 'total':
            expected = [index['kinds'][i] for i in expected]
        if modes != expected and modes != accepted.get('refresh', {}).get(window, {}).get('value'):
            yield f'refresh {window} {expected} -> {modes}'
    yield from card_changes(index, row, case, run)


def read_index(image):
    index = receipts.read(INDEX)
    if index['version'] != 1 or index['image'] != image or index['emulator'] != rec.EMULATOR:
        raise ValueError('unsupported CrossPoint reference')
    return index


def read_summary(folder):
    summary = receipts.read(folder / 'receipts.json')
    rec.check_source(summary, False)
    names = [r['case'] for r in summary['cases']]
    if not names or len(names) != len(set(names)):
        raise ValueError('expected distinct cases')
    return summary


def read_case(index, folder, summary, record):
    name = record['case']
    if name not in index['cases']:
        raise ValueError('no comparison: ' + index['excluded'].get(name, 'unknown case'))
    if record['source'] != 'capture':
        raise ValueError('expected a fresh Crust capture')
    row = index['cases'][name]
    root = folder / name
    case = root / name
    meta, _ = rec.compare.read_capture(root)
    run, = meta['runs']
    if run['name'] != name or run['machine'] != 'x3' or meta['rtc'] != rec.capture.RTC:
        raise ValueError('wrong case, board or RTC')
    if rec.emulator(meta['emulator']) != rec.emulator(summary['environment']['emulator']):
        raise ValueError('emulator mismatch')
    if contracts.contract_hash(run['contract'], 'x3') != row['contract']:
        raise ValueError('changed fixture or steps')
    contracts.validate_recording(case, run, run['contract'])
    count = receipts.read(root / 'receipt.json')['refreshes']
    return row, case, run, count


def compare(folder, image):
    index = read_index(image)
    summary = read_summary(folder)
    failed = False
    for record in summary['cases']:
        name = record['case']
        try:
            row, case, run, count = read_case(index, folder, summary, record)
            for problem in differences(index, row, case, run, count):
                print(f'{name}: {problem}')
                failed = True
        except (ValueError, KeyError, TypeError, IndexError, OSError) as exc:
            print(f'{name}: {exc}')
            failed = True
    return int(failed)


def exceptions(row):
    accepted = row.get('accepted', {})
    for part in ('shots', 'refresh'):
        for key, change in list(accepted.get(part, {}).items()):
            yield part, key, change
    if 'card' in accepted:
        yield 'card', None, accepted['card']


def narrow_card(index, row, run, change):
    expected = dict(index['files'][i] for i in row['card'])
    actual = run['card_files']
    if actual == expected:
        raise ValueError('no remaining card difference')
    # A repaired dialog may still have a different screenshot uptime. Never
    # keep accepting the old dialog bitmap under the time exception.
    if change['causes'] == ['time']:
        with redirect_stdout(io.StringIO()):
            _, original = stored_card.split_screenshots(run['name'], expected)
        change.pop('pixel_cache', None)
        change['volatile']['screenshots'] = [list(p) for p in original]
    elif change['causes'] == ['07']:
        change.pop('volatile')
    elif change['causes'] == ['03']:
        # Without the uptime exception, even the screenshot path must match.
        with redirect_stdout(io.StringIO()):
            _, photos = stored_card.split_screenshots(run['name'], actual)
        if actual.keys() != expected.keys() or [list(p) for p in photos] != change['volatile']['screenshots']:
            raise ValueError('expected just the shifted dialog at the published path')
        change.pop('volatile')
        change['files'] = {p: v for p, v in actual.items()
                           if stored_card.SCREENSHOT.fullmatch(p) and expected[p] != v}
    else:
        raise ValueError('no proof rule for remaining card causes')


def prove(index, folder, pending):
    if not folder:
        raise ValueError('mixed causes require --proof DIR for ' + ', '.join(sorted(pending)))
    summary = read_summary(folder)
    records = {r['case']: r for r in summary['cases']}
    missing = pending.keys() - records.keys()
    if missing:
        raise ValueError(f'missing proof cases: {sorted(missing)}')
    for name, changes in pending.items():
        record = records[name]
        row, case, run, count = read_case(index, folder, summary, record)
        rec.check_inventory(folder / name, record)
        for part, key, change in changes:
            if part == 'card':
                narrow_card(index, row, run, change)
                continue
            if part == 'shots':
                field = 'pixels'
                expected = row[part][key][0]
                observed = pixels(case / 'run/shots' / (key + '.png'))
            else:
                field = 'value'
                expected = row[part][key]
                if key != 'total':
                    expected = [index['kinds'][i] for i in expected]
                observed = refreshes(run, count)[key]
            if observed == expected or observed == change[field]:
                raise ValueError(f'{name} {key}: expected a distinct remaining difference')
            change[field] = observed
        for problem in differences(index, row, case, run, count):
            raise ValueError(f'{name}: {problem}')


def write_index(index):
    # Keep screen order and one reviewable line per case.
    def compact(value):
        return json.dumps(value, ensure_ascii=False, separators=(',', ':'))

    fields = ('cases', 'excluded')
    header = {k: v for k, v in index.items() if k not in fields}
    with tempfile.NamedTemporaryFile('w', dir=INDEX.parent, delete=False, encoding='utf8') as out:
        out.write(compact(header)[:-1])
        for field in fields:
            out.write(',\n"' + field + '":{\n')
            out.write(',\n'.join(compact(k) + ':' + compact(v) for k, v in index[field].items()))
            out.write('\n}')
        out.write('}\n')
    Path(out.name).replace(INDEX)


def retire(image, causes, proof):
    index = read_index(image)
    unknown = causes - index['causes'].keys()
    if unknown:
        raise ValueError(f'unknown causes: {sorted(unknown)}')
    pending = {}
    for name, row in index['cases'].items():
        for part, key, change in exceptions(row):
            if causes.isdisjoint(change['causes']):
                continue
            remaining = [c for c in change['causes'] if c not in causes]
            if remaining:
                change['causes'] = remaining
                pending.setdefault(name, []).append((part, key, change))
                continue
            accepted = row['accepted']
            if key is not None:
                del accepted[part][key]
            if key is None or not accepted[part]:
                del accepted[part]
            if not accepted:
                del row['accepted']
    if pending:
        prove(index, proof, pending)
    for code in causes:
        del index['causes'][code]
    write_index(index)
