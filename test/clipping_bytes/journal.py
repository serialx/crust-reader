"""Compare per-action storage and reservation traces with the NOTES2 parent."""
import copy
import gzip
import json
from collections import Counter
from pathlib import Path

REFERENCE = Path(__file__).with_name('journal.json.gz')


def scenarios(cases):
    selected = {c['id']: dict(c, trace=True) for c in cases if c['id'].startswith(
        ('journal-', 'delete-with-id', 'delete-journal-', 'remote-delete', 'finish-deletions'))}
    duplicate = copy.deepcopy(selected['journal-skip-acknowledged'])
    deleted = b'gone'.ljust(65, b'\0').hex()
    duplicate['files'][0]['bytes'] = deleted * 2 + 'abcd'
    duplicate['id'] = 'duplicate-with-tail'
    selected[duplicate['id']] = duplicate
    selected['failed-reopen'] = dict(duplicate, id='failed-reopen', failures={'open': 2})
    live = selected['remote-delete']
    skip = copy.deepcopy(duplicate)
    skip['id'] = 'live-before-duplicate'
    skip['files'][0]['bytes'] = live['ops'][1]['clipping']['id'] + deleted * 2 + 'ff'
    skip['files'].extend(live['files'])
    skip['ops'][-1]['offset'] = 130
    selected[skip['id']] = skip
    return list(selected.values())


def trace(binary, cases, run):
    selected = scenarios(cases)
    rows = run(binary, selected)
    refusals = []
    for case, row in zip(selected, rows):
        for i, op in enumerate(row['ops']):
            if op['op'] not in ('next_deletion', 'remove', 'finish_deletions'):
                continue
            for n in range(1, len(op['allocations']) + 1):
                refused = copy.deepcopy(case)
                refused['id'] += f'-refuse-{i}-{n}'
                refused['ops'][i]['refuse'] = n
                refusals.append(refused)
    if refusals:
        rows.extend(run(binary, refusals))
    for row in rows:
        start = 0
        for op in row['ops']:
            end = op.pop('events')
            op['calls'] = Counter(event.split(':', 1)[0] for event in row['io'][start:end])
            start = end
    return {row['id']: row for row in rows}


def check(binary, cases, run, compare, rust):
    actual = trace(binary, cases, run)
    with gzip.open(REFERENCE) as stream:
        expected = json.load(stream)
    if not rust:
        # C++ uses host new. The reservation transcript belongs to the shipping
        # Rust owner at d490e7a90. Card bytes and order come from both owners.
        expected = {name: expected[name] for name in actual}
        for row in expected.values():
            for op in row['ops']:
                op['allocations'] = []
    compare(expected, actual)
    assert [r['offset'] for r in actual['live-before-duplicate']['deletions']] == [130, 195]
    row = actual['duplicate-with-tail']
    for target in [row['io'], row['ops'][-1]['allocations'], row['deletions']]:
        target.append('fault')
        try:
            compare(expected, actual)
        except AssertionError:
            target.pop()
        else:
            raise AssertionError('undetected journal fault')
    print(f'{len(actual)} journal traces passed')
