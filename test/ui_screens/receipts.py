#!/usr/bin/env python3
"""Paired unit captures with panel and heap evidence. Only offline parents can hit."""
import argparse
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from contextlib import contextmanager
import fcntl
from functools import lru_cache, partial
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import resource
import subprocess
import sys
import time

import capture
import compare
import contracts
import core_set
import fault
import guard_pair
import network_heap
import opds_download
from receipt_store import Receipts, inventory, key_digest
import gate_store
import themes

HERE = capture.HERE
ROOT = HERE.parents[1]
DEFAULT_STORE = Path('/tmp/crust/keep/receipts')
POOL = max(1, (os.cpu_count() or 1) * 2 // 3)
OPDS = re.compile(r'opds/(x[34])-o0-d([01])-(.+)')
X3_BOOT = re.compile(r'x3-o0-d[01]-boot(?:-t[0-4])?')
HARNESS = [HERE / name for name in (
    'receipts.py', 'receipt_store.py', 'capture.py', 'contracts.py', 'fixtures.py', 'themes.py', 'fault.py',
    'screens.json', 'core_set.py', 'guard_pair.py', 'compare.py', 'network_heap.py', 'opds_download.py',
    'opds_download.steps', 'lane_kit/B/E/fat35.py', 'stored_card.py', 'session_clock.py')] + [ROOT / name for name in (
        'test/panel_reference/reference.py', 'test/xtc_diff/generate.py', 'scripts/generate_device_control_fixtures.py',
        'scripts/git_branch.py', 'scripts/gate_store.py')]


def read(path):
    return json.loads(path.read_bytes())


def environment(args):
    identity = read(args.emulator_identity)
    for tool in ('cli', 'qemu', 'wire_plugin', 'heap_plugin', 'rom'):
        if capture.sha(identity[tool]) != identity[tool + '_sha256']:
            raise ValueError(f'{tool} identity mismatch')
    # The CLI locates the ROM and heap plugin relative to the QEMU package.
    package = Path(identity['qemu']).parent.parent
    for tool, directory in [('rom', 'share/qemu'), ('heap_plugin', 'plugins')]:
        path = Path(identity[tool])
        if not path.samefile(package / directory / ('esp32c3-rom.bin' if tool == 'rom' else path.name)):
            raise ValueError(f'{tool} outside the selected emulator')
    return dict(emulator=identity, harness={str(p.relative_to(ROOT)): capture.sha(p) for p in HARNESS},
                host=[platform.system(), platform.machine(), platform.python_version()],
                gdb=capture.sha(args.gdb))


def selections(names):
    suite = core_set.suite()
    cases = contracts.declared_cases(suite) | contracts.declared_cases(suite, {'themes': list(range(5))})
    for name in names:
        opds = OPDS.fullmatch(name)
        if name not in cases and not (opds and opds[3] in opds_download.CASES):
            raise ValueError(f'Unsupported case: {name}')
        yield name, cases.get(name)


def marked_steps(group, *args):
    for step in ordinary_steps(group, *args):
        yield step
        # Boot is sampled by session command once GDB has confirmed the stop.
        if step.startswith('mark:after-') and group.get('fault') != 'boot-exit':
            yield 'heap:' + step.removeprefix('mark:after-')


ordinary_steps = capture.steps_for


def finish_boot(cli, case, worker):
    """heap:boot resumes the guest at Boot exit. Stop at Home's first refresh."""
    run = case / 'run'
    deadline = time.monotonic() + 90
    while True:
        if (run / 'session.json').exists():
            lines = (run / 'run.jsonl').read_bytes().splitlines(keepends=True)
            if lines and lines[-1].endswith(b'\n') and json.loads(lines[-1]).get('text') == 'heap:boot':
                break
        if worker.done():
            worker.result()
            raise RuntimeError(f'{case}: boot session ended early')
        if time.monotonic() >= deadline:
            raise RuntimeError(f'{case}: boot session did not start')
        time.sleep(0.01)

    def control(action, *steps):
        subprocess.run([cli, action, '--session', run, *steps], check=True, timeout=10,
                       stdout=subprocess.DEVNULL)

    try:
        events = capture.records(run / 'run.jsonl')
        if (len(events) < 2 or events[-2].get('text') != 'mark:after-boot' or
                events[-1].get('text') != 'heap:boot' or not events[-1]['ok']):
            raise RuntimeError(f'{case}: boot heap step failed')
        before = events[-2]['panel_refreshes']
        # The controller logs a refresh on command 0x12. Do not wait for
        # BUSY to release: the next pass can start then.
        while (case / 'panel.trace').read_text().count('uc8279_refresh ') <= before:
            if worker.done() or time.monotonic() >= deadline:
                raise RuntimeError(f'{case}: boot transfer still open')
            time.sleep(0.001)
        control('do', 'hmp:stop')
        return before + 1
    finally:
        control('stop')


def boot_transfer_complete(wire):
    # Each parsed row is a closed CS interval. END alone can also follow
    # the command byte without any data. Home writes a full X3 plane here.
    return (len(wire) >= 3 and wire[-3].startswith('13 1 ') and
            wire[-2].startswith(f'- {792 * 528 // 8} ') and wire[-1].startswith('12 1 '))


def instrument(identity):
    """Only in a dedicated worker process, like core_set.hook and HDR1."""
    def steps(*args):
        return list(marked_steps(*args))

    capture.steps_for = contracts.steps_for = steps
    fault.run_with_breakpoint = partial(fault.run_with_breakpoint, boot_heap=True)
    themes.resolve = lru_cache(maxsize=1)(themes.resolve)

    class Trace(subprocess.Popen):
        def __init__(self, args, *rest, **kwargs):
            if isinstance(args, list) and args[:2] == [identity['cli'], 'run']:
                case = Path(args[args.index('--out') + 1]).parent
                args.extend(['--trace', '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={case}/wire"])
            super().__init__(args, *rest, **kwargs)

    subprocess.Popen = Trace


@contextmanager
def slot(numbers):
    while True:
        for i in numbers:
            with Path(f'/tmp/crust/emulator.slot{i}').open('a') as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    continue
                yield i
                return
        time.sleep(0.2)


def capture_one(args, name, root, identity, number):
    opds = OPDS.fullmatch(name)
    expected_refreshes = None
    if opds:
        board, dark, action = opds.groups()
        port = opds_download.resolve_port(args.port, number)
        counts = opds_download.run(args.staged, identity, root, board, int(dark), action, args.gdb, port)
        if counts != opds_download.CASES[action]:
            raise ValueError(f'{name}: OPDS refresh counts {counts}')
        case = root
    else:
        board = name[:2]
        case = root / name
        options = argparse.Namespace(plugin=None, names=[name], build=args.staged,
                                     emulator_identity=args.emulator_identity, out=root, gdb=args.gdb)
        if X3_BOOT.fullmatch(name):
            # The CLI's stop command waits for the capture process to be reaped.
            with ThreadPoolExecutor(1) as pool:
                worker = pool.submit(core_set.capture_cases, options)
                expected_refreshes = finish_boot(identity['cli'], case, worker)
                worker.result()
        else:
            core_set.capture_cases(options)
    # Keep the raw trace, heap snapshots, actual shots, logs and configuration.
    (case / 'run/card.img').unlink(missing_ok=True)
    events = capture.records(case / 'run/run.jsonl')
    if (not Path(events[0]['qemu'][0]).samefile(identity['qemu']) or
            not Path(events[0]['trace']).samefile(identity['heap_plugin'])):
        raise ValueError(f'{name}: unexpected QEMU or trace plugin')
    wire, _, refreshes = guard_pair.wire(case / 'wire', 0x12 if board == 'x3' else 0x20)
    if expected_refreshes is not None:
        if not boot_transfer_complete(wire):
            raise ValueError(f'{name}: boot transfer still open')
        if refreshes != expected_refreshes:
            raise ValueError(f'{name}: expected {expected_refreshes} boot refreshes, got {refreshes}')
    if re.fullmatch(r'x4-o0-d[01]-boot(?:-t[0-4])?', name) and refreshes != 1:
        raise ValueError(f'{name}: expected one X4 Boot refresh, got {refreshes}')
    heap = network_heap.read(case, args.staged / 'firmware.elf')
    shots = {e['name']: capture.sha(case / 'run' / e['file']) for e in events if e.get('step') == 'shot'}
    if not heap.peaks or list(shots) != [mark[0] for mark in heap.marks]:
        raise ValueError(f'{name}: incomplete heap or picture record')
    capture.save(root / 'receipt.json', dict(shots=shots, refreshes=refreshes, heap=heap._asdict(),
                                            wire=hashlib.sha256('\n'.join(wire).encode()).hexdigest()))


def cpu():
    return sum(sum(resource.getrusage(who)[:2]) for who in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN))


def take(args, shared, name, selection, previous):
    start, used = time.monotonic(), cpu()
    root = args.out / name
    root.parent.mkdir(parents=True, exist_ok=True)
    numbers = [previous['slot']] if previous and not selection else args.slots
    if numbers[0] not in args.slots:
        raise ValueError(f'{name}: reserve the same OPDS slot as the parent')
    network = network_heap.is_network(name)
    eligible = args.side == 'parent' and selection and not network and not gate_store.storable(selection[0])
    checksum = number = None
    source = 'capture'

    def fresh():
        with slot(numbers) as held:
            capture_one(args, name, root, shared['emulator'], held)
            return held

    if eligible:
        contract = contracts.expected_contract(core_set.suite(), *selection)
        key = dict(shared, case=name, contract=contract)
        store = Receipts(args.store)
        with store.hold(key_digest(key)):
            checksum = store.restore(key, root)
            if checksum:
                source = 'store'
            else:
                number = fresh()
                run, = read(root / 'manifest.json')['runs']
                contracts.validate_recording(root / name, run, contract)
                if not gate_store.used_radio(root / name):
                    if shared != inputs(args):
                        raise ValueError('Capture inputs changed before publication')
                    checksum = store.publish(key, root)
    else:
        number = fresh()
    files = key_digest(inventory(root))
    row = dict(case=name, source=source, slot=number, entry_sha256=checksum, files_sha256=files,
               cpu=cpu() - used, wall=time.monotonic() - start)
    if previous:
        old = args.parent / name
        if key_digest(inventory(old)) != previous['files_sha256']:
            raise ValueError(f'Parent files changed: {name}')
        left, right = (read(p / 'receipt.json') for p in (old, root))
        if selection:
            row['pictures'] = compare.compare(old, root)
        else:
            row['pictures'] = dict(passed=left['shots'] == right['shots'])
            row['sd_equal'] = read(old / 'files.json') == read(root / 'files.json')
        row['wire_equal'] = all(left[k] == right[k] for k in ('wire', 'refreshes'))
        a, b = (network_heap.Reading(**r['heap']) for r in (left, right))
        row['heap'] = network_heap.judge([a], [b], network, record=True)
        row['passed'] = (row['pictures']['passed'] and row['wire_equal'] and row.get('sd_equal', True)
                         and row['heap']['action'] in ('record', 'accept'))
    print(f"{args.side} {source} {name} {checksum or '-'}", flush=True)
    return row


def inputs(args):
    return dict(environment(args), artifacts=gate_store.artifacts(args.build),
                traced_bin=capture.sha(args.staged / 'firmware.bin'))


def run(args):
    previous = {}
    if args.side == 'candidate':
        parent = read(args.parent / 'receipts.json')
        if parent['side'] != 'parent' or parent['environment'] != environment(args) or parent['port'] != args.port:
            raise ValueError('Incompatible parent, harness, emulator or port')
        previous = {row['case']: row for row in parent['cases']}
        args.cases = list(previous)
    if not args.cases or len(args.cases) != len(set(args.cases)):
        raise ValueError('Expected distinct cases')
    selected = list(selections(args.cases))
    args.out.mkdir(parents=True)
    with guard_pair.trace_build(args.build) as args.staged:
        shared = inputs(args)
        with ProcessPoolExecutor(args.jobs, initializer=instrument, initargs=(shared['emulator'],)) as pool:
            work = [pool.submit(take, args, shared, n, case, previous.get(n)) for n, case in selected]
            rows = [job.result() for job in work]
        if shared != inputs(args):
            raise ValueError('Capture inputs changed during run')
    artifacts = shared.pop('artifacts')
    del shared['traced_bin']
    if args.side == 'parent':
        Receipts(args.store).gc(args.max_mib << 20)
    capture.save(args.out / 'receipts.json', dict(side=args.side, port=args.port, environment=shared,
                                                 artifacts=artifacts, cases=rows))
    hits = sum(row['source'] == 'store' for row in rows)
    print(f"{args.side}: {len(rows) - hits} captured, {hits} from the store. See {args.out / 'receipts.json'}")
    failed = [row['case'] for row in rows if not row.get('passed', True)]
    if failed:
        raise ValueError(f'Comparison failed: {failed}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest='side', required=True)
    for side in ('parent', 'candidate', 'gc'):
        p = modes.add_parser(side)
        if side != 'candidate':
            p.add_argument('--store', type=Path, default=DEFAULT_STORE)
            p.add_argument('--max-mib', type=int, default=8192)
        if side == 'gc':
            continue
        p.add_argument('--build', type=Path, required=True)
        p.add_argument('--emulator-identity', type=Path, required=True)
        p.add_argument('--gdb', type=Path, required=True)
        p.add_argument('--out', type=Path, required=True)
        p.add_argument('--jobs', type=int, choices=(1, 2), default=1)
        p.add_argument('--port', type=int, default=opds_download.DEFAULT_PORT)
        p.add_argument('--slots', type=int, choices=range(1, POOL + 1), nargs='+', default=list(range(1, POOL + 1)))
        if side == 'parent':
            p.add_argument('--cases', nargs='+', required=True)
        else:
            p.add_argument('--parent', required=True, type=Path)
    args = parser.parse_args()
    if getattr(args, 'max_mib', 0) < 0:
        parser.error('Negative size limit')
    if args.side == 'gc':
        print(Receipts(args.store).gc(args.max_mib << 20), 'bytes remain')
    else:
        args.out = args.out.resolve()
        run(args)


if __name__ == '__main__':
    try:
        main()
    except (ValueError, RuntimeError, KeyError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
