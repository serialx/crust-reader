#!/usr/bin/env python3
"""Plan paired emulator cases for a numbered integration step using this checkout's harness."""
import argparse
from collections import defaultdict
import hashlib
import json
import subprocess

from capture import HERE
from contracts import declared_cases
import themes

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
    # Plan each run once: a theme case that repeats an ordinary case or another theme case is left out.
    planned = {(g['id'], g.get('theme')) for g in themes.distinct(
        [*themes.declared(suite), *themes.declared(suite, range(5))])}
    expanded = declared_cases(suite, dict(groups=themes.EXPANDED, themes=list(range(5))))
    cases.update({name: case for name, case in expanded.items()
                  if (case[0]['id'], case[0].get('theme')) in planned})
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


# See README "Build inputs and exclusions". Only reviewed host suites qualify.
# New test directories and scripts need classification before they can be skipped.
HOST_SUITES = set("""boot_ui cmake dictionary_ui font_installer font_manifest_reader home_ui
keyboard_oracle opds_client ota_policy plugin_catalog plugin_event_budget reader_children
reader_document_id reader_protection replay_ownership settings_store stack_routes text_golden
text_settings theme_oracle transfer_host ui_catalog ui_network ui_runtime ui_settings
ui_updates ui_utility web_wire""".split())
HOST_FILES = set("""test/CMakeLists.txt test/popup_ports.py test/test_gate.py
test/test_plugin_browse_list_index.py test/test_rust_display_features.py test/theme_ports.py
scripts/compare_firmware.py scripts/firmware_size_history.py scripts/gate.py scripts/rust_size.py
scripts/rust_speed.py scripts/rust_speed.tsv scripts/rust_ports/ports.lock
scripts/rust_ports/dynamic.lock scripts/rust_ports/policy.txt scripts/rust_ports/fbf-compare.policy
scripts/rust_ports/fbf-compare.lock scripts/rust_ports/fbf-compare.dynamic.lock""".split())
ORACLE_INPUTS = {'test/ui_updates/UiUpdateOracle.cpp', 'test/ui_updates/oracle_flags.py'}


def host_only(path):
    if path in ORACLE_INPUTS:
        return False
    if path in HOST_FILES:
        return True
    if path.endswith('.md') and ('/' not in path or path.startswith(('docs/', '.agents/', 'scripts/'))):
        return True
    parts = path.split('/')
    return len(parts) >= 3 and parts[0] == 'test' and parts[1] in HOST_SUITES


def shared_harness(path):
    return path in ORACLE_INPUTS or path.startswith((
        'test/ui_screens/', 'test/panel_reference/', 'test/xtc_diff/', 'test/image_golden/',
        'scripts/generate_device_control_fixtures.py', 'scripts/gate_evidence.py',
    ))


def mapped_groups(data):
    result = defaultdict(set)
    for row in data['sources']:
        result[row['source']].update(row.get('groups', []))
    for module in data.get('modules', []):
        for path in module['paths']:
            result[path].update(['*'] if module.get('full') else module['groups'])
    return dict(result)


def coverage(commit):
    try:
        data = json.loads(git('show', commit + ':test/ui_screens/coverage.json'))
    except (subprocess.CalledProcessError, ValueError):
        return None
    return mapped_groups(data)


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
    shared = []
    for path in sorted(changed):
        groups = {g for table in maps if table for g in table.get(path, [])}
        if '*' in groups or shared_harness(path):
            shared.append(path)
            continue
        if not groups and path not in reviewed and not host_only(path):
            unresolved.append(path)
        for group in sorted(groups):
            if group.endswith('*'):
                matches = {key for key in index if not key.endswith('/') and key.startswith(group[:-1])}
                if matches:
                    requested.update(matches)
                    continue
            if group not in index:
                full = full or f'unavailable group: {group}'
            else:
                requested.add(group)
    reasons = []
    if unresolved:
        reasons.append('unknown reach: ' + json.dumps(unresolved))
    if shared:
        reasons.append('shared inputs: ' + json.dumps(shared))
    if reasons:
        full = full or ', '.join(reasons)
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
        # The planning checkout can supply new caller evidence for older revisions.
        local = mapped_groups(json.loads((HERE / 'coverage.json').read_text()))
        full, parts = select(changed, [coverage(parent), coverage(candidate), local], args.step,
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
