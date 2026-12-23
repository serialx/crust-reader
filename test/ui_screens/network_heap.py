#!/usr/bin/env python3
"""Judge paired heap readings of one case and say which readings to take next.

Take one reading per build first. A network case that fails the limits gets
three readings per build, then six of the parent and three of the candidate.
Any other case must be equal in the first pair. A release or RC always needs
three readings per build for a network case (--release). In the unit tier and
in a join, --record reports the marks of a network case after the first pair and
does not fail. The verification rules, "Network heap comparisons", say what the
limits mean. Exit status: 0 accept or record, 1 stop and report, 2 input error, 3 more readings needed.
"""
import argparse
import json
from pathlib import Path
import re
import sys

METRICS = ('free', 'min_free', 'largest')
LOWER_LIMIT = 256  # bytes, for free and minimum free heap
LADDER = ((1, 1), (3, 3), (6, 3))  # readings of the parent and the candidate
# Groups and supplement actions that use the radio, or enter from a screen
# that can. The offline fixtures (fixture-upd-, fixture-kosync-,
# fixture-koauth-, fixture-opds-, fixture-plugin- and fixture-hub-) stage
# their screen without the radio and never vary, so they are not listed.
NETWORK = ('wf-', 'settings-tap', 'prompt', 'wifi', 'fixture-wifi', 'transfer', 'calibre',
           'hotspot', 'ota', 'font-download', 'plugins', 'plugin-', 'opds', 'koreader',
           'reader-sync', 'clock')
NETWORK_FAMILIES = ('web', 'opds', 'clock', 'plugin', 'complete')


def is_network(case):
    """Whether heap marks of a case ID from select_cases.py can vary."""
    family, _, name = case.rpartition('/')
    match = re.fullmatch(r'x[34]-(?:o[0-3]-)?(?:d[01]-)?(.+)', name)
    if not match:
        raise ValueError(f'Not a case ID: {case}')
    return family in NETWORK_FAMILIES or match[1].removeprefix('back-').startswith(NETWORK)


def read(path):
    """The (mark, free, min_free, largest) rows of one capture."""
    path = Path(path)
    if path.is_dir():
        files = [path / name for name in ('run/run.jsonl', 'run.jsonl', 'heap.json') if (path / name).is_file()]
        if not files:
            raise ValueError(f'No run.jsonl or heap.json in {path}')
        path = files[0]
    if path.suffix == '.json':
        rows = [tuple(row) for row in json.loads(path.read_text())]
    else:
        events = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
        events = [e for e in events if e.get('step') == 'heap']
        if any(e.get('ok') is False or any(h['corrupt'] for h in e.get('heaps', [])) for e in events):
            raise ValueError(f'Failed or corrupt heap mark in {path}')
        rows = [(e['name'], *(e[metric] for metric in METRICS)) for e in events]
    if not rows:
        raise ValueError(f'No heap marks in {path}')
    return rows


def failures(parent, candidate, network, shift=0):
    """The marks outside the limits. shift is an explained constant change."""
    names = [row[0] for row in parent[0]]
    if any([row[0] for row in reading] != names for reading in [*parent, *candidate]):
        raise ValueError('The readings have different heap marks')
    result = []
    for index, name in enumerate(names):
        for column, metric in enumerate(METRICS, 1):
            old = [reading[index][column] for reading in parent]
            new = [reading[index][column] for reading in candidate]
            moved = [value - shift for value in new] if metric != 'largest' else new
            reasons = []
            if not network:
                if len({*old, *moved}) != 1:
                    reasons.append('differs outside the network groups')
            else:
                if max(moved) < min(old) or min(moved) > max(old):
                    reasons.append('ranges are disjoint')
                if metric != 'largest' and min(moved) < min(old) - LOWER_LIMIT:
                    reasons.append(f'lower by more than {LOWER_LIMIT} bytes')
                if metric == 'largest' and not set(moved) <= set(old):
                    reasons.append('largest free block changed')
            if reasons:
                result.append(dict(mark=name, metric=metric, parent=old, candidate=new, reasons=reasons))
    return result


def judge(parent, candidate, network, shift=0, release=False, record=False):
    """Return the action (accept, record, more or stop) with the readings to have next."""
    taken = len(parent), len(candidate)
    if taken not in LADDER:
        raise ValueError(f'Expected 1+1, 3+3 or 6+3 readings, got {taken[0]}+{taken[1]}')
    failed = failures(parent, candidate, network, shift)
    result = dict(network=network, readings=list(taken), shift=shift, release=release, failures=failed)
    if network and failed and record:
        return dict(result, action='record')
    step = LADDER.index(taken)
    if network and (failed and taken != LADDER[-1] or release and step == 0):
        return dict(result, action='more', next=list(LADDER[step + 1]))
    return dict(result, action='stop' if failed else 'accept')


def report(case, result):
    print(f"{case}: {result['action']} after {'+'.join(map(str, result['readings']))} readings"
          + (f", take {'+'.join(map(str, result['next']))}" if result['action'] == 'more' else '')
          + (f", shift {result['shift']} bytes" if result['shift'] else ''))
    for row in result['failures']:
        print(f"  {row['mark']} {row['metric']}: parent {row['parent']}, candidate {row['candidate']}: "
              + ', '.join(row['reasons']))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('case', help='case ID as printed by select_cases.py')
    p.add_argument('--parent', nargs='+', type=Path, required=True, help='case directories, run.jsonl or heap.json')
    p.add_argument('--candidate', nargs='+', type=Path, required=True)
    p.add_argument('--shift', type=int, default=0,
                   help='explained constant change of free and minimum heap in bytes, for example -2048')
    tier = p.add_mutually_exclusive_group()
    tier.add_argument('--release', action='store_true', help='require three readings per build')
    tier.add_argument('--record', action='store_true', help='unit tier and join: report a network case, never fail it')
    args = p.parse_args()
    try:
        result = judge([read(path) for path in args.parent], [read(path) for path in args.candidate],
                       is_network(args.case), args.shift, args.release, args.record)
    except (OSError, ValueError, KeyError) as error:
        print(f'{args.case}: {error}', file=sys.stderr)
        return 2
    report(args.case, result)
    return dict(accept=0, record=0, stop=1, more=3)[result['action']]


if __name__ == '__main__':
    sys.exit(main())
