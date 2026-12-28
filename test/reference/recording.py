"""Translate a completed stock receipts.py capture into portable parts."""
import ast
from functools import lru_cache
import hashlib
import json
from pathlib import Path
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
UI = HERE.parent / 'ui_screens'
sys.path[:0] = [str(UI), str(HERE.parents[1] / 'scripts')]
import capture
import compare
import contracts
import core_set
import network_heap
import receipts
import themes
import panel

IMAGE = '245a295525d7291141590cb58b373b936e7483d4470aea2f4cb2f425b6414c27'
EMULATOR = 'a8e44c639dc89820a0b0bf196e883451be9b78d4ea08190b905d463409f2e905'
TRACED = 'a0dacf4fd9b1985b0ffe43a3e21d10b11f0a674e906b1a6f263a27c596aa280f'
PARTS = {'panel', 'refresh', 'shots', 'frames', 'card', 'heap', 'manifest', 'steps', 'seed', 'inputs'}
# Keep producer code. Exclude planning, command-line wrappers, reporting,
# comparison and cache policy even when they share a module with producers.
PRODUCERS = {
    'capture.py': None, 'fixtures.py': None, 'fault.py': None,
    'contracts.py': 'input_files staged_files expected_contract contract_hash validate_recording validate_puts',
    'stored_card.py': 'MTIME VOCAB CLIP COPIES digest inventory seed record',
    'lane_kit/B/E/fat35.py': None,
    'themes.py': 'DEFAULT initial case_name resolve instrument observe',
    'receipts.py': 'X3_BOOT ordinary_steps marked_steps finish_boot boot_transfer_complete instrument capture_one',
    'core_set.py': 'CASE split suite capture_cases',
    'guard_pair.py': 'image_tools trace_build',
    'network_heap.py': 'METRICS DRIVER PRINT OPEN DRAW allocation_sites allocations caller peaks boot_peaks mark_blocks capture_file read',
    '../panel_reference/reference.py': 'wire',
    '../xtc_diff/generate.py': None,
    '../../scripts/generate_device_control_fixtures.py': None,
    '../../scripts/git_branch.py': 'loaded_digest seal_image',
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(',', ':')).encode()


def source_key(data, names):
    if not names:
        return digest(data)
    # Use AST for boundaries, original source for a Python-version-independent key.
    lines = data.splitlines(keepends=True)
    wanted = set(names.split())
    sections = []
    for node in ast.parse(data).body:
        if isinstance(node, ast.Assign):
            name = getattr(node.targets[0], 'id', None)
        else:
            name = getattr(node, 'name', None)
        if name in wanted:
            wanted.remove(name)
            start = min([node.lineno] + [d.lineno for d in getattr(node, 'decorator_list', [])])
            sections.extend(lines[start - 1:node.end_lineno])
    if wanted:
        raise ValueError(f'Check capture dependencies: {sorted(wanted)}')
    return digest(b''.join(sections))


def producers():
    keys = {name: source_key((UI / name).read_bytes(), names) for name, names in PRODUCERS.items()}
    keys['panel'] = source_key((HERE / 'panel.py').read_bytes(), 'requests form decode')
    return keys


WIRE = HERE.parent / 'panel_reference/wire.c'


@lru_cache
def wire_dependencies(include):
    # Same include paths as setup_emulator.build_wire. Ask the compiler for
    # transitive dependencies too. Never put installation paths in the key.
    try:
        flags = shlex.split(subprocess.check_output(['pkg-config', '--cflags', 'glib-2.0'], text=True))
        deps = subprocess.check_output(['cc', '-M', '-I', include, *flags, WIRE], text=True)
    except subprocess.CalledProcessError as exc:
        raise ValueError('cannot identify wire plugin headers') from exc
    paths = shlex.split(deps.split(':', 1)[1].replace('\\\n', ' '))
    qemu, host = [], []
    for path in map(Path, paths):
        if path == WIRE or path.name == 'SDKSettings.json':
            continue
        if path.is_relative_to(include):
            qemu.append(path)
        else:
            host.append((path.name, capture.sha(path)))
    if not qemu:
        raise ValueError('missing QEMU wire plugin headers')
    return qemu, digest(encode(sorted(host)))


def wire_diagnostics(identity):
    values = {key: identity[key] for key in ('wire_plugin_sha256', 'wire_host_headers_sha256')
              if key in identity}
    if 'qemu' in identity:
        _, host = wire_dependencies(Path(identity['qemu']).parent.parent / 'include')
        values['wire_host_headers_sha256'] = host
    return values


def emulator(identity):
    keys = ('cli', 'qemu', 'heap_plugin', 'rom', 'cli_asset', 'qemu_asset')
    result = {k: identity[k] for k in ('release_version', 'cli_version', 'qemu_version',
                                       *(key + '_sha256' for key in keys))}
    source = capture.sha(WIRE)
    if identity.get('wire_source_sha256', source) != source:
        raise ValueError('wire.c source changed')
    if 'qemu' in identity:
        include = Path(identity['qemu']).parent.parent / 'include'
        qemu, _ = wire_dependencies(include)
        headers = digest(encode(sorted((str(p.relative_to(include)), capture.sha(p)) for p in qemu)))
        if identity.get('wire_qemu_headers_sha256', headers) != headers:
            raise ValueError('wire plugin headers changed')
    else:
        headers = identity['wire_qemu_headers_sha256']
    return dict(result, wire_source_sha256=source, wire_qemu_headers_sha256=headers)


def stored_emulator(identity, expected):
    # The original, immutable manifest blobs predate the source stamp. Their
    # content keys still check the diagnostic binary digest, like any byte.
    if 'wire_plugin_sha256' in identity or 'wire_headers_sha256' in identity:
        identity = dict(identity)
        identity.setdefault('wire_qemu_headers_sha256', expected['wire_qemu_headers_sha256'])
    return emulator(identity)


def definitions(names):
    suite = core_set.suite()
    # receipts.instrument inserts a heap observation after each picture.
    for name, selection in receipts.selections(names):
        if not name.startswith('x3-') or not selection:
            raise ValueError(f'{name}: expected a stock X3 case')
        group, board, orientation, dark = selection
        contract = contracts.expected_contract(suite, *selection)
        watch = capture.watches_start(suite, group, orientation, dark)
        contract['steps'] = list(receipts.marked_steps(group, board, watch))
        yield name, contract


def inputs(run, start, rtc):
    contract = run['contract']
    settings = contract['configs']['settings.json']
    return dict(rtc=rtc, guest_clock=start['guest_clock'], pacing=start['pacing'],
                timing=start['timing'], ghosting=start['ghosting'], animate=start['animate'],
                power_hold_ms=start['power_hold_ms'], panel=contract.get('panel', 'uc8253'),
                gauge_overrides=contract.get('gauge', {}), default_display_percent=80,
                current_ma=80 if contract.get('gauge', {}).get('charging') else None,
                station_mac='52:54:00:12:34:56', card_mib=start['card']['size_mib'],
                random_seed=None, stored_theme=settings.get('uiTheme', themes.DEFAULT),
                theme=contract.get('theme', settings.get('uiTheme', themes.DEFAULT)),
                orientation=settings['orientation'], settings='/.crosspoint/settings.json',
                fault=contract['fault'], seed_mtime='2024-01-01T00:00:00')


def refresh(run):
    return [{k: s[k] for k in ('id', 'startup', 'refresh_requests', 'controller_refreshes',
                                'panel_refreshes') if k in s} for s in run['screens']]


def check_source(summary, reference, *, migrating=False):
    # Require freshly produced receipts from this checkout at ingestion.
    # The lasting key in the index only includes the producer functions above.
    env = summary['environment']
    for file in PRODUCERS:
        path = (UI / file).resolve()
        if env['harness'][str(path.relative_to(receipts.ROOT))] != capture.sha(path):
            raise ValueError(f'stale receipt source {file}')
    if reference and summary['artifacts']['firmware.bin'] != IMAGE:
        raise ValueError('image is not step 57')
    identity = emulator(env['emulator'])
    if digest(encode(identity)) != EMULATOR and not migrating:
        raise ValueError('wrong emulator identity')
    return identity


def collect(root, summary, row, contract, reference):
    name = row['case']
    case = root / name
    if row['source'] != 'capture':
        raise ValueError('expected a fresh capture')
    meta, _ = compare.read_capture(root)
    run, = meta['runs']
    if run['name'] != name or run['artifact_dir'] != name or run['machine'] != 'x3':
        raise ValueError('manifest case mismatch')
    if emulator(meta['emulator']) != emulator(summary['environment']['emulator']):
        raise ValueError('emulator mismatch')
    if reference and meta['artifacts']['firmware.bin'] != TRACED:
        raise ValueError('traced image mismatch')
    for k in ('firmware.elf', 'partitions.bin', 'bootloader.bin'):
        if meta['artifacts'][k] != summary['artifacts'][k]:
            raise ValueError(f'image mismatch {k}')
    contracts.validate_recording(case, run, contract)
    receipt = receipts.read(root / 'receipt.json')
    form = panel.decode(case)
    if form['refreshes'] != receipt['refreshes']:
        raise ValueError('panel refresh count differs from receipt')
    if reference:
        check_wire(form, receipt)
    shots = {}
    for s in run['screens']:
        path = f"{name}/run/shots/{s['id']}.png"
        if s['image'] != path or capture.sha(root / path) != s['png_sha256']:
            raise ValueError(f'picture changed: {path}')
        shots[path] = s['png_sha256']
    if receipt['shots'] != {Path(p).stem: v for p, v in shots.items()}:
        raise ValueError('picture inventory differs from receipt')
    if not receipt['heap']['peaks'] or list(receipt['shots']) != [m[0] for m in receipt['heap']['marks']]:
        raise ValueError('incomplete heap')
    frames = {p.name: capture.sha(p) for p in (case / 'run/frames').glob('*.png')}
    if not frames:
        raise ValueError('missing diagnostic frames')
    start = capture.records(case / 'run/run.jsonl')[0]
    seed = {f['destination']: [f['sha256'], (case / f['source']).stat().st_size]
            for f in contract['staged']}
    if run['seed'] != {p: v[0] for p, v in seed.items()}:
        raise ValueError('seed mismatch')
    if run['group'] in ('clippings', 'panel-uc8279d-clippings', 'vocabulary-append',
                        'vocabulary-history', 'vocabulary-html'):
        raise ValueError('v1 has no timed sidecar for this group')
    # Store only relative paths and portable comparison fields. The effective
    # contract replaces the whole-suite hash. The producer key replaces file hashes.
    for k in ('build', 'host_seconds', 'suite_sha256', 'harness_sha256'):
        meta.pop(k, None)
    meta['emulator'] = emulator(meta['emulator'])
    meta.update(wire_diagnostics(summary['environment']['emulator']))
    for k in ('command', 'host_seconds', 'theme_probe'):
        run.pop(k, None)
    for screen in run['screens']:
        for k in ('guest_ms', 'host_seconds', 'panel_refresh_ms'):
            screen.pop(k, None)
    return dict(panel=form, shots=shots, frames=frames, heap=receipt['heap'],
                card=run['card_files'], refresh=refresh(run), manifest=meta, seed=seed,
                inputs=inputs(run, start, meta['rtc']), steps=contract['steps'])


def payloads(parts):
    for path, key in parts['shots'].items():
        yield 'shots', path, key
    run, = parts['manifest']['runs']
    for file, key in parts['frames'].items():
        yield 'frames', f"{run['name']}/run/frames/{file}", key
    for f in run['contract']['staged']:
        yield 'seed', f"{run['name']}/{f['source']}", f['sha256']


def check_wire(form, receipt):
    if digest('\n'.join(form['cs']).encode()) != receipt['wire']:
        raise ValueError('panel CS digest differs from receipt')


def check_inventory(root, row):
    actual = receipts.key_digest(receipts.inventory(root))
    if actual != row['files_sha256']:
        raise ValueError('receipt file inventory changed')


def compare_parts(name, left, right, store, candidate, tmp):
    for part in ('panel', 'refresh', 'inputs', 'seed', 'steps'):
        if left[part] == right[part]:
            continue
        if part == 'panel':
            for i, (a, b) in enumerate(zip(left[part]['cs'], right[part]['cs'])):
                if a != b:
                    raise ValueError(f'panel CS row {i + 1}: {a} != {b}')
            raise ValueError('panel length or refresh kinds/count changed')
        raise ValueError(f'{part} changed')
    # compare.py reads the actual candidate files and the checked reference
    # shots. Only stock groups without time-dependent sidecar files are v1.
    for path, key in left['shots'].items():
        out = tmp / path
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(store.get(key))
    (tmp / 'manifest.json').write_bytes(encode(left['manifest']))
    new = tmp / 'candidate'
    new.mkdir()
    (new / name).symlink_to((candidate / name).resolve(), target_is_directory=True)
    (new / 'manifest.json').write_bytes(encode(right['manifest']))
    result = compare.compare(tmp, new)
    if not result['passed']:
        raise ValueError(f"pictures or refresh: {result['results']}")
    a, b = (network_heap.Reading(**p['heap']) for p in (left, right))
    verdict = network_heap.judge([a], [b], network_heap.is_network(name), record=True)
    network_heap.report(name, verdict)
    if verdict['action'] not in ('accept', 'record'):
        raise ValueError(f"heap {verdict['action']}")
    return result['screens']
