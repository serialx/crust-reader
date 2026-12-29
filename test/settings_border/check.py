"""Guard the Settings family and the shared bodies it uses before conditional compilation."""
import csv
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import idiom_ratchet as ratchet

FIELDS = ('unsafe', 'exports', 'imports', 'gates')
GROUP_FIELDS = (*FIELDS, 'unsafe_statements', 'unsafe_lines')
SESSION = 'session adapters'
LIMITS = {
    SESSION: (153, 5, 16, 13, 92, 253),
    'broad': (191, 9, 24, 19, 97, 284),
    'safe family': (0, 0, 0, 0, 0, 0),
}


def gates(path):
    # Count attributes and cfg! expressions, including the inherited Text preview expression.
    tokens, _, ends = ratchet.lex((ROOT / path).read_text())
    count = 0
    for i, token in enumerate(tokens):
        if token == '#' and tokens[i + 1] == '[' and tokens[i + 2] in ('cfg', 'cfg_attr'):
            condition = tokens[i + 3:ends[i + 1]]
        elif token == 'cfg' and tokens[i:i + 3] == ['cfg', '!', '(']:
            condition = tokens[i + 3:ends[i + 2]]
        else:
            continue
        if any(t == 'test' or 'test"' in t or 'compare"' in t for t in condition):
            count += 1
    return count


def compare(label, actual, limits, fields=FIELDS):
    print(label, *actual, sep='\t')
    for key, value, limit in zip(fields, actual, limits, strict=True):
        if value > limit:
            yield f'{label}: {key} {value} exceeds {limit}'


def check(files):
    with (HERE / 'scope.tsv').open() as f:
        scope = {path: group for group, path in csv.reader(f, delimiter='\t')}
    if len(scope) < 69:
        yield 'Settings scope lost a path'
    for path in files:
        if path.startswith(('rust/crates/xp-ffi/src/app/settings', 'rust/crates/xp-ffi/src/app/epub/children/text')):
            scope[path] = SESSION
        elif path.startswith(('rust/crates/crust-settings/src/', 'rust/crates/crust-app/src/settings_widgets')):
            scope[path] = 'safe family'
    for path in scope.keys() - files.keys():
        yield f'{path}: missing from production inventory'

    def counts(path):
        row = files[path]
        return (*(row.get(key, 0) for key in FIELDS[:-1]), gates(path))

    print('scope', *GROUP_FIELDS, sep='\t')
    rows = {path: (*counts(path), row.get('unsafe_statements', 0), row.get('unsafe_lines', 0))
            for path, row in files.items() if path in scope}
    for group, limits in LIMITS.items():
        members = [row for path, row in rows.items() if group == 'broad' or scope[path] == group]
        yield from compare(group, tuple(map(sum, zip(*members))), limits, GROUP_FIELDS)
    print('kernel', *FIELDS, sep='\t')
    with (HERE / 'kernels.tsv').open() as f:
        for body in csv.DictReader(f, delimiter='\t'):
            path = body['path']
            if not all(body[k] for k in ('class', 'duty', 'callers')):
                yield f'{path}: incomplete contract'
            if path not in files:
                yield f'{path}: missing kernel'
                continue
            yield from compare(path, counts(path), tuple(int(body[key]) for key in FIELDS))


def main():
    inventory = {}
    snapshot = ratchet.snapshot(inventory=inventory)
    files = ratchet.with_import_counts(snapshot['production'], inventory)['files']
    errors = list(check(files))
    if errors:
        raise SystemExit('\n'.join(errors))


if __name__ == '__main__':
    main()
