#!/usr/bin/env python3
"""Record or compare fresh X3 receipt directories against step 57."""
import argparse
import datetime
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import zipfile
import zlib

import recording as rec
from recording import digest, encode

INDEX = rec.HERE / 'step57/index.json'
STORE = Path.home() / 'pio-slots/crust-reference'
VERSION = 1
HEX = re.compile('[0-9a-f]{64}')


@contextmanager
def context(name, part):
    try:
        yield
    except (ValueError, OSError, KeyError, TypeError, IndexError, zlib.error, zipfile.BadZipFile) as exc:
        raise ValueError(f'{name} {part}: {exc}') from exc


def checked(key):
    if not HEX.fullmatch(key):
        raise ValueError(f'invalid digest {key}')
    return key


def relative(path):
    if not path or path.startswith('/') or any(p in ('', '.', '..') for p in path.split('/')):
        raise ValueError(f'invalid relative path {path}')
    return path


class Store:
    def __init__(self, root):
        self.root = root

    def path(self, key):
        return self.root / checked(key)[:2] / key

    def put(self, data):
        key = digest(data)
        path = self.path(key)
        if path.exists():
            self.get(key)
            return key
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
            temp.write(zlib.compress(data))
        os.replace(temp.name, path)
        return key

    def get(self, key):
        stream = zlib.decompressobj()
        data = stream.decompress(self.path(key).read_bytes())
        if not stream.eof or stream.unused_data or digest(data) != key:
            raise ValueError(f'bad blob digest {key}')
        return data


def entry(index, name):
    with context(name, 'index'):
        if name not in index['cases']:
            raise ValueError('case missing from index')
        row = index['cases'][name]
        if row['image'] != rec.IMAGE:
            raise ValueError('wrong image')
        if set(row['parts']) != rec.PARTS:
            raise ValueError(f"wrong parts {rec.PARTS ^ row['parts'].keys()}")
        for part, key in row['parts'].items():
            with context(name, part):
                checked(key)
        return row


def validate(index, names, pin=None):
    if index['version'] != VERSION or not names:
        raise ValueError('empty selection or unsupported index version')
    if index['producers'] != rec.producers():
        raise ValueError('capture producer changed')
    if digest(encode(rec.emulator(index['emulator']))) != (pin or rec.EMULATOR):
        raise ValueError('emulator identity changed')
    for name in names:
        entry(index, name)
    for name, contract in rec.definitions(names):
        with context(name, 'definition'):
            row = entry(index, name)
            if row['contract'] != rec.contracts.contract_hash(contract, 'x3'):
                raise ValueError('case contract changed')
            if row['fixture'] != contract['fixture'] or row['parts']['steps'] != digest(encode(contract['steps'])):
                raise ValueError('fixture or actions changed')
            key = row['parts']['seed']
            seed = index['seeds'][key]
            if digest(encode(seed)) != key or {p: v[0] for p, v in seed.items()} != {
                    f['destination']: f['sha256'] for f in contract['staged']}:
                raise ValueError('seed changed')
            for path, (sha, size) in seed.items():
                checked(sha)
                relative(path.removeprefix('/'))
                if type(size) is not int or size < 0:
                    raise ValueError(f'invalid seed size {path}')


def load(index, name, store, keys=None):
    row = entry(index, name)
    parts = {}
    for part, key in row['parts'].items():
        with context(name, part):
            parts[part] = json.loads(store.get(key))
            if keys is not None:
                keys.add(key)
    with context(name, 'manifest'):
        meta = parts['manifest']
        run, = meta['runs']
        if run['name'] != name or run['artifact_dir'] != name:
            raise ValueError('case mismatch')
        if 'wire_plugin_sha256' in meta['emulator']:
            meta['wire_plugin_sha256'] = meta['emulator']['wire_plugin_sha256']
        meta['emulator'] = rec.stored_emulator(meta['emulator'], index['emulator'])
        rec.check_image(row['image'], meta['artifacts'])
        if meta['emulator'] != index['emulator']:
            raise ValueError('emulator mismatch')
        if rec.contracts.contract_hash(run['contract'], 'x3') != row['contract']:
            raise ValueError('wrong contract')
        if run['contract']['steps'] != parts['steps'] or run['seed'] != {
                path: item[0] for path, item in parts['seed'].items()}:
            raise ValueError('seed or actions mismatch')
        if run['card_files'] != parts['card'] or rec.refresh(run) != parts['refresh']:
            raise ValueError('stored card or refresh mismatch')
        if {s['image']: s['png_sha256'] for s in run['screens']} != parts['shots']:
            raise ValueError('shot inventory mismatch')
    sizes = {key: size for key, size in parts['seed'].values()}
    for part, path, key in rec.payloads(parts):
        with context(name, part + ' ' + path):
            relative(path)
            data = store.get(key)
            if part == 'seed' and len(data) != sizes[key]:
                raise ValueError('wrong seed size')
            if keys is not None:
                keys.add(key)
    return parts


def add(index, name, root, parts, store):
    run, = parts['manifest']['runs']
    contract = run['contract']
    for part, path, key in rec.payloads(parts):
        with context(name, part):
            if store.put((root / relative(path)).read_bytes()) != key:
                raise ValueError(f'changed file {path}')
    keys = {part: store.put(encode(value)) for part, value in parts.items()}
    index['seeds'][keys['seed']] = parts['seed']
    index['cases'][name] = dict(image=rec.IMAGE, fixture=contract['fixture'],
                                contract=rec.contracts.contract_hash(contract, 'x3'), parts=keys)


# The chapter check in capture.py only runs for reader-index-failed.
# The stock run_with_breakpoint caller never supplies "after", so it
# cannot enter fault.py's changed arm.
PIC58 = {
    'capture.py': ('3dbc80ac281eef97b2227b22429973cf8f82c54916dd05752c80400a9fde1841',
                   '75ec043a6903d3c646e6602f7c57dea67a41a558ab318d79ab8a1c50869412b6'),
    'fault.py': ('4a508cb5df859d643b75425afef61463574ae1e69614229e988b3a33c8784ca6',
                 'f34ce6786377ffee745cb5c5cce04db1a714e066246c4855504eeacf143042a4'),
}
# Only boot-exit splits the last heap command from the CLI script. The
# receipt worker binds boot_heap for every fault, but only Boot uses it.
# The extra X4 refresh check cannot run in this X3 index.
TOOLS66 = {
    'fault.py': ('f34ce6786377ffee745cb5c5cce04db1a714e066246c4855504eeacf143042a4',
                 '1b120ecc39b9f54ec93ab1c4eb80e228f87b567324f785bde997dfa26fa91b9c'),
    'receipts.py': ('ceac7c9de3aa74647f0825565676bbada1c0dfcabe64b82e86360a9ccdae09ab',
                    'c4c190e8d19a8124f2132a9e1e322aa09d3b0f195208ef36d27bf0d4081d5a5f'),
}
MIN_PROOF = 60


def group(name):
    return re.sub(r'-t[0-4]$', '', name.split('-', 3)[3])


def wire_migration(index, identity):
    # A one-time change of representation, never permission to change QEMU.
    old = index['emulator']
    before = digest(encode(old))
    after = digest(encode(identity))
    if before not in {
        'f9d53e84a5ac2e3de7368bacdabb4cf3a9b7d79e0bbda471344bd2bdc939c645',  # local binary
        '3dcf030134a785e266667b8aa072cdf51b0541398375c42e090c8a1a783a40a2',  # all headers
    }:
        raise ValueError('unknown legacy emulator')
    # Neither legacy key lets us extract the QEMU header digest separately.
    # Bind the migration to the reviewed headers from the pinned release.
    if identity['wire_qemu_headers_sha256'] != '2a637486365ca2f013d1eba26cec54c2ce4b838f04b0895b8696b05d4d3cdf57':
        raise ValueError('QEMU wire plugin headers changed')
    if rec.EMULATOR not in (before, after) or rec.stored_emulator(old, identity) != identity:
        raise ValueError('emulator changed beyond wire plugin identity')
    return dict(old=before, new=after)


def pin_updates(migration):
    import published
    old, new = migration['old'], migration['new']
    source = Path(rec.__file__)
    code = source.read_text()
    if f"EMULATOR = '{rec.EMULATOR}'" not in code:
        raise ValueError('missing emulator pin')
    other = published.INDEX.read_text()
    if json.loads(other)['emulator'] != old or other.count(f'"emulator":"{old}"') != 1:
        raise ValueError('wrong CrossPoint emulator pin')
    return {source: code.replace(f"EMULATOR = '{old}'", f"EMULATOR = '{new}'"),
            published.INDEX: other.replace(f'"emulator":"{old}"', f'"emulator":"{new}"')}


def restamp(index, names, migration=None):
    old, new = index['producers'], rec.producers()
    changes = {k: (old.get(k), new.get(k)) for k in old.keys() | new.keys() if old.get(k) != new.get(k)}
    if not changes and not migration:
        raise ValueError('capture producers already current')
    required = set(index['cases'])
    if changes == PIC58 or not changes:
        required = {n for n in required if group(n) == 'reader-index-failed'}
    elif changes == TOOLS66:
        required = {name for name, selection in rec.receipts.selections(required)
                    if selection[0].get('fault') == 'boot-exit'}
    missing = required - names
    if missing:
        raise ValueError(f'missing required cases: {sorted(missing)}')
    groups = {group(n) for n in index['cases']}
    if len(names) < MIN_PROOF or {group(n) for n in names} != groups:
        raise ValueError(f'expected at least {MIN_PROOF} cases covering every group')
    # Validate the entire proposed index. Publish only after all comparisons.
    proof = dict(old=old, new=new, count=len(names), cases_sha256=digest(encode(sorted(names))))
    if migration:
        proof['emulator'] = migration
    return dict(index, producers=new, restamps=[*index.get('restamps', []), proof])


def ingest(args, index, store):
    recording = args.command == 'record'
    stamping = args.command == 'restamp'
    legacy = stamping and 'wire_qemu_headers_sha256' not in index['emulator']
    migration = None
    sources = {}
    for folder in args.receipts:
        summary = rec.receipts.read(folder / 'receipts.json')
        identity = rec.check_source(summary, recording or stamping, migrating=legacy)
        if legacy and not migration:
            migration = wire_migration(index, identity)
            index['emulator'] = identity
        if identity != index.setdefault('emulator', identity):
            raise ValueError(f'{folder}: wrong emulator')
        for row in summary['cases']:
            name = row['case']
            if args.cases and name not in args.cases:
                continue
            if name in sources or (recording and name in index['cases']):
                raise ValueError(f'{name}: duplicate case')
            sources[name] = (folder / name, summary, row)
    if not sources or (args.cases and set(args.cases) != sources.keys()):
        raise ValueError(f'missing receipt cases: {set(args.cases or []) - sources.keys()}')
    if stamping:
        index = restamp(index, set(sources), migration)
        validate(index, index['cases'], migration['new'] if migration else None)
    elif not recording:
        validate(index, sources)
    for name, contract in rec.definitions(sources):
        root, summary, row = sources[name]
        with context(name, 'capture'):
            parts = rec.collect(root, summary, row, contract, recording or stamping)
            if recording:
                rec.check_inventory(root, row)
                add(index, name, root, parts, store)
            else:
                left = load(index, name, store)
                if stamping:
                    # Both image tuples were checked independently by load and collect.
                    old = left['manifest']['artifacts']
                    new = parts['manifest']['artifacts']
                    if old | {'firmware.elf': new['firmware.elf'], 'firmware.bin': new['firmware.bin']} != new:
                        raise ValueError('other manifest artifacts changed')
                with tempfile.TemporaryDirectory() as tmp:
                    count = rec.compare_parts(name, left, parts, store, root, Path(tmp))
                rec.check_wire(parts['panel'], rec.receipts.read(root / 'receipt.json'))
                rec.check_inventory(root, row)
                print(f'{name}: panel CS, SDK kinds, refresh counts, startup, themes, '
                      f'{count} named pictures and stored files match')
    if recording or stamping:
        # One line per case for review, with seed inventories shared across cases.
        header = {k: v for k, v in index.items() if k not in ('seeds', 'cases')}
        data = encode(header).decode()[:-1]
        for field in ('seeds', 'cases'):
            rows = [encode(k).decode() + ':' + encode(v).decode() for k, v in sorted(index[field].items())]
            data += ',"' + field + '":{\n' + ',\n'.join(rows) + '}'
        data += '}\n'
        if len(data.encode()) > 2_000_000:
            raise ValueError('index exceeds 2 MB')
        args.index.parent.mkdir(parents=True, exist_ok=True)
        updates = {}
        if migration:
            if args.index.resolve() != INDEX.resolve():
                raise ValueError('wire migration requires the repository index')
            updates = pin_updates(migration)
        updates[args.index] = data
        pending = {}
        for path, content in updates.items():
            with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
                tmp.write(content.encode())
            pending[path] = tmp.name
        for path, staged in pending.items():
            os.replace(staged, path)
    else:
        print('Protocol unavailable for stock cases. Sampled frames are diagnostic only, not judged. '
              'Normalized RESET wall times and seed FAT mtime. Ignored host paths, timing and '
              'suite-wide hashes after checking producers and effective contracts. Heap uses unit rules.')
    print(f'{args.command}: {len(sources)} cases')


def export_card(index, name, dest, store):
    parts = load(index, name, store)
    dest.mkdir(parents=True)
    for path, (key, size) in parts['seed'].items():
        out = dest / relative(path.removeprefix('/'))
        out.parent.mkdir(parents=True, exist_ok=True)
        data = store.get(key)
        if len(data) != size:
            raise ValueError(f'{name} seed size {path}')
        with out.open('xb') as f:
            f.write(data)
        # Local midnight, as stored by the FAT fixture.
        stamp = datetime.datetime(2024, 1, 1).timestamp()
        os.utime(out, (stamp, stamp))
    print(f'{name}: exported {len(parts["seed"])} seed files')


def check_counts(index):
    """Check the frozen scope, independently of future selector policy."""
    from collections import Counter
    lines = INDEX.with_name('groups.tsv').read_text().splitlines()
    expected = {group: int(count) for _, group, count in
                (line.split('\t') for line in lines if not line.startswith('#'))}
    actual = Counter(group(n) for n in index['cases'])
    if actual != expected:
        raise ValueError(f'index group counts differ: {actual.items() ^ expected.items()}')


def verify(index, store):
    keys = set()
    for name in index['cases']:
        load(index, name, store, keys)
    return keys


def archive(args, index, store):
    if args.command == 'export':
        keys = verify(index, store)
        with zipfile.ZipFile(args.archive, 'x') as out:
            out.write(args.index, 'index.json')
            for key in sorted(keys):
                out.write(store.path(key), key)
        print(rec.capture.sha(args.archive), args.archive)
        return
    if rec.capture.sha(args.archive) != checked(args.sha256):
        raise ValueError('archive SHA-256 mismatch')
    with tempfile.TemporaryDirectory() as tmp, zipfile.ZipFile(args.archive) as src:
        if src.read('index.json') != args.index.read_bytes():
            raise ValueError('archive does not match checked-in index')
        staged = Store(Path(tmp))
        for key in src.namelist():
            if key != 'index.json':
                path = staged.path(key)
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open('xb') as out:
                    out.write(src.read(key))
        keys = verify(index, staged)
        if len(keys) + 1 != len(src.namelist()):
            raise ValueError('unexpected archive member')
        for key in keys:
            store.put(staged.get(key))
        print(f'imported {len(keys)} blobs')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--index', type=Path, default=INDEX)
    parser.add_argument('--store', type=Path, default=STORE)
    modes = parser.add_subparsers(dest='command', required=True)
    for mode in ('record', 'compare', 'restamp'):
        p = modes.add_parser(mode)
        p.add_argument('receipts', type=Path, nargs='+')
        if mode == 'restamp':
            p.set_defaults(cases=None)
        else:
            p.add_argument('--cases', nargs='+')
    modes.add_parser('verify').add_argument('--index-only', action='store_true')
    modes.add_parser('list')
    p = modes.add_parser('show')
    p.add_argument('case')
    p.add_argument('part', choices=sorted(rec.PARTS))
    for mode in ('export', 'import'):
        p = modes.add_parser(mode)
        p.add_argument('archive', type=Path)
        if mode == 'import':
            p.add_argument('sha256')
    for mode in ('export-card', 'export-pictures'):
        p = modes.add_parser(mode)
        p.add_argument('case')
        p.add_argument('dest', type=Path)
    args = parser.parse_args(argv)
    store = Store(args.store)
    if args.command == 'record' and not args.index.exists():
        index = dict(version=VERSION, producers=rec.producers(), seeds={}, cases={})
    else:
        index = rec.receipts.read(args.index)
    if args.command in ('record', 'compare', 'restamp'):
        if args.command == 'record' and index['cases']:
            validate(index, index['cases'])
        return ingest(args, index, store)
    if args.command in ('export-card', 'export-pictures', 'show'):
        validate(index, [args.case])
        if args.command == 'show':
            print(json.dumps(load(index, args.case, store)[args.part], indent=2))
            return
        if args.command == 'export-pictures':
            parts = load(index, args.case, store)
            args.dest.mkdir(parents=True)
            (args.dest / 'panel.json').write_bytes(encode(parts['panel']))
            for part, path, key in rec.payloads(parts):
                if part in ('shots', 'frames'):
                    out = args.dest / part / Path(path).name
                    out.parent.mkdir(exist_ok=True)
                    with out.open('xb') as file:
                        file.write(store.get(key))
            print('Exported named shots and diagnostic frames')
            return
        return export_card(index, args.case, args.dest, store)
    validate(index, index['cases'])
    if args.command == 'verify':
        if args.index.resolve() == INDEX.resolve():
            check_counts(index)
        if not args.index_only:
            print(len(verify(index, store)), 'verified blobs')
        print(len(index['cases']), 'verified index entries')
    elif args.command == 'list':
        for name, row in index['cases'].items():
            print(name, row['fixture'], row['parts']['steps'])
    else:
        archive(args, index, store)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, OSError, TypeError, zipfile.BadZipFile) as error:
        sys.exit(str(error))
