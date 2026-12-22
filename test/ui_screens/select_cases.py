#!/usr/bin/env python3
"""Plan paired emulator cases for a numbered integration step using this checkout's harness."""
import argparse
from collections import defaultdict
import hashlib
import json
import subprocess

from capture import HERE
from contracts import declared_cases

EXPANDED = """keyboard-layers bookmarks files koreader library-search opds wifi wifi-populated
general display controls reader-settings reader-text library-settings bluetooth clock status-cache
fixture-settings-home-button theme-picker home-theme-0 home-theme-1 home-theme-2 home-theme-3
home-theme-4 fixture-opds-browse fixture-frontlight-mono fixture-frontlight-warm""".split()

# Step 37 supplemental runner selectors. Preserve different probes and deliberate repeats.
FAMILIES = {
    'launch': """about arabic back-calibre back-clock back-koreader-auth back-opds-offline
        back-plugins back-reader-sync back-transfer bt-full fac-nested file-cancel fontlib
        fontlib-delete fontlib-warm gestures invalid lang layout preview prompt remap remap-reset
        remove russian sections settings-tap timeout transfer-forget transfer-populated
        transfer-save transfer-tap uninstall wf-cancel wf-connected wf-warm""",
    'plugin': 'fetch hub login loopremove',
    'return': 'image-png jpeg wifi-forget-cancel',
    'rename': 'files-t0 files-t1 files-t2 files-t3 files-t4',
    'park': 'boot recover sd',
    'sleep': """sleep-0 sleep-1 sleep-2 sleep-3 sleep-4 sleep-5 sleep-6 sleep-7 sleep-8
        sleep-custom-image sleep-cover-3 sleep-cover-4 sleep-cover-8 sleep-overlay-image
        sl3-exit sl3-list sl3-keyboard sl3-epub sl3-percent sl3-xtc sl3-recapture sl3-interval
        sl3-toolbar sl3-file-dialog sl3-txt sl3-txt-cover sl3-epub-cover sl3-alpha sl3-gray
        sl3-bad sl3-history sl3-manual sl3-timeout sl3-keyboard-overlay sl3-keyboard-alpha
        sl3-percent-overlay sl3-sd sl3-oom""",
    'warm': 'sleep-custom-image sleep-cover-3 sl3-txt-cover sl3-epub-cover',
    'custom': 'crash-7 crash-8 message-7 message-8 qr-7 qr-8',
    'wake': """vcom0 vcom1 vcom2 vcom3 vcom4 vcom5 vcom7 vcom8 mode0 mode1 mode2 mode3 mode4
        mode5 mode6 mode7 mode8 auto-home auto-files key-files auto-lib key-lib auto-settings
        key-settings auto-child key-child auto-keyboard key-keyboard auto-dialog key-dialog
        auto-epub key-epub auto-menu key-menu auto-xtc key-xtc auto-txt key-txt auto-toolbar
        key-toolbar auto-viewer key-viewer xtc3 xtc4 xtc8 multi oversize regular mono stale
        damaged cover-overlay cover-gray overlay-missing""",
    'update': """status-cache firmware-error ota general font-download firmware-error-cancel
        status-cache-cancel ota-cancel font-download-cancel recovery firmware-error-repeat status-cache-repeat""",
    'opds': 'book cover license sign-in cancel failed search',
    'clock': 'success failure cancel picker',
}


def supplements(groups):
    for family, names in FAMILIES.items():
        actions = names.split()
        if family == 'update':
            actions += [g for g in groups if g.startswith('fixture-upd-')]
        for action in actions:
            for board in ('x3', 'x4'):
                if action == 'back-clock' and board == 'x4':
                    continue
                for dark in (0, 1):
                    yield f'{family}/{board}-o0-d{dark}-{action}'
    for entry, x3, x4 in [('calibre', 3, 4), ('settings', 3, 7), ('transfer', 3, 4)]:
        for board, count in [('x3', x3), ('x4', x4)]:
            for i in range(1, count + 1):
                yield f'web/{board}-{entry}-held{i}'
    yield from ['web/x3-calibre-split2', 'web/x4-calibre-split4', 'web/x4-calibre-split5',
                'web/x3-transfer-abort-chunk']
    for board in ('x3', 'x4'):
        for key in ('up', 'down'):
            yield f'timeout/{board}-o0-d0-{key}'


def inventory():
    suite = json.loads((HERE / 'screens.json').read_text())
    cases = declared_cases(suite)
    cases.update(declared_cases(suite, dict(groups=EXPANDED, themes=list(range(5)))))
    cases.update(declared_cases(suite, dict(groups=['transfer'], themes=[4], machines=['x3'],
                                            orientations=[0], dark=[0])))
    by_group = defaultdict(set)
    for name, (group, *_) in cases.items():
        by_group[group['id']].add(name)
    for name in supplements(list(by_group)):
        by_group[name.split('/')[0] + '/'].add(name)
    return dict(by_group)


def git(*args):
    return subprocess.check_output(['git', *args], cwd=HERE, stderr=subprocess.PIPE).decode()


def revision(value):
    try:
        return git('rev-parse', '--verify', '--end-of-options', value + '^{commit}').strip()
    except subprocess.CalledProcessError:
        raise ValueError(f'bad revision: {value}') from None


def coverage(commit):
    try:
        data = json.loads(git('show', commit + ':test/ui_screens/coverage.json'))
    except (subprocess.CalledProcessError, ValueError):
        return None
    result = defaultdict(set)
    for row in data['sources']:
        result[row['source']].update(row.get('groups', []))
    return dict(result)


# Known supplement consumers. Review indirect consumers and task-card additions separately.
DEPENDENCIES = {
    ('sleep-',): ['sleep/', 'warm/', 'wake/', 'custom/'],
    ('boot', 'crash', 'sd-error'): ['park/', 'custom/'],
    ('xtc', 'reader', 'toolbar'): ['wake/'],
    ('files',): ['rename/', 'launch/'],
    ('image', 'wifi-forget-cancel'): ['return/'],
    ('display',): ['timeout/', 'launch/'],
    ('fixture-upd-', 'ota', 'firmware-error', 'font-download', 'status-cache'): ['update/'],
    ('clock',): ['clock/'],
    ('opds', 'fixture-opds-'): ['opds/'],
    ('plugin', 'fixture-plugin-', 'fixture-hub-'): ['plugin/'],
    ('calibre', 'hotspot', 'transfer'): ['web/'],
    ('wifi', 'fixture-wifi-'): ['opds/', 'clock/', 'plugin/', 'web/', 'launch/', 'return/'],
}


def bucket(name):
    return hashlib.sha256(name.encode('utf-8')).digest()[-1] % 8


def select(changed, maps, step, reviews=(), include=(), full=None):
    index = inventory()
    universe = set().union(*index.values())
    guards = set(json.loads((HERE / 'guards.json').read_text()))
    if guards - universe:
        raise ValueError(f'undeclared guards: {sorted(guards - universe)}')
    reviewed = set()
    requested = set(include)
    for review in reviews:
        path, _, groups = review.partition('=')
        if path not in changed or not groups:
            raise ValueError(f'expected CHANGED_PATH=GROUP[,GROUP...]: {review}')
        reviewed.add(path)
        if groups != 'none':
            requested.update(groups.split(','))
    if requested - index.keys():
        raise ValueError(f'unknown groups or families: {sorted(requested - index.keys())}')
    if None in maps:
        full = full or 'coverage map unavailable'
    unresolved = []
    for path in sorted(changed):
        groups = {g for table in maps if table for g in table.get(path, [])}
        if not groups and path not in reviewed:
            unresolved.append(path)
        if groups - index.keys():
            full = full or f'unavailable groups: {sorted(groups - index.keys())}'
        requested.update(groups)
    if unresolved and not full:
        full = 'unknown reach: ' + json.dumps(unresolved)
    for group in requested.copy():
        if not group.endswith('/'):
            for prefixes, families in DEPENDENCIES.items():
                if group.startswith(prefixes):
                    requested.update(families)
    reachable = universe - guards if full else set().union(*(index[g] for g in requested)) - guards
    rotating = {n for n in universe - guards - reachable if bucket(n) == step % 8}
    return full, {'guard': sorted(guards), 'reachable': sorted(reachable), 'slice': sorted(rotating)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('parent')
    parser.add_argument('candidate')
    parser.add_argument('step', type=int)
    parser.add_argument('--review', action='append', default=[], metavar='PATH=GROUP[,GROUP...]')
    parser.add_argument('--include', action='append', default=[], metavar='GROUP_OR_FAMILY')
    parser.add_argument('--full', metavar='REASON', help='force full coverage, e.g. release or shared ABI')
    args = parser.parse_args()
    if args.step < 0 or args.full == '':
        parser.error('use a nonnegative step and a nonempty reason')
    try:
        parent, candidate = revision(args.parent), revision(args.candidate)
        paths = git('diff', '--no-renames', '--name-only', '-z', parent, candidate, '--')
        changed = set(paths.split('\0')) - {''}
        full, parts = select(changed, [coverage(parent), coverage(candidate)], args.step,
                             args.review, args.include, args.full)
    except (ValueError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))
    if full:
        print('full', full)
    for label, names in parts.items():
        print(f'[{label}] {len(names)}')
        for name in names:
            print(name)


if __name__ == '__main__':
    main()
