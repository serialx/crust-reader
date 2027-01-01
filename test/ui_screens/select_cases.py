#!/usr/bin/env python3
"""Plan paired emulator cases for a numbered integration step using this checkout's harness."""
import argparse
from collections import defaultdict
from fnmatch import fnmatchcase
import math
import json
from pathlib import Path
import re
import subprocess

import core_set
from capture import DEFAULT_MACHINES, HERE, MACHINES, save
from contracts import declared_cases
import exercise
import guard_pair
import plugin_service
import themes
import sync_lane

# Step 37 supplemental runner selectors. Preserve different probes and deliberate repeats.
FAMILIES = {
    'launch': """about arabic back-calibre back-clock back-koreader-auth back-opds-offline
        back-plugins back-reader-sync back-transfer bt-full fac-nested file-cancel fontlib
        fontlib-delete fontlib-warm gestures invalid lang layout preview prompt remap remap-reset
        remove russian sd-error crash sections settings-tap timeout transfer-forget transfer-populated
        transfer-save transfer-tap uninstall wf-cancel wf-connected wf-warm""",
    'plugin': 'fetch hub login loopremove',
    'complete': 'login',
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

# What captures each family. capture.py takes only cases without a prefix. See the README
# section "Lane cases" for the integration runners. An entry for one case wins over its family.
KIT = 'integration kit, lanes.py'
RUNNERS = {
    **core_set.SD_LIST_GUARDS,
    **dict.fromkeys(guard_pair.BARS, 'guard_pair.py'),
    'exercise/': 'guard_pair.py',
    'service/': 'plugin_service.py',
    'opds/': 'opds_download.py',
    'timeout/': 'guard_pair.py',
    'sync/': 'sync_lane.py',
    'web/x3-transfer-abort-chunk': 'guard_pair.py',
    'wake/x4-o0-d0-auto-xtc': 'guard_pair.py',
}


def runner(name):
    """The script that captures this case."""
    if '/' not in name:
        return 'capture.py'
    if name.startswith('opds/') and name.endswith('-search'):
        return KIT
    return RUNNERS.get(name) or RUNNERS.get(name.split('/')[0] + '/') or KIT


def supplements(groups):
    yield 'sleep/x3-o0-d0-sl3-reader-index-failed'
    for case in plugin_service.CASES:
        yield f'service/x3-o0-d0-{case}'
    for case in sync_lane.CASES:
        yield f'sync/x3-o0-d0-{case}'
    for family, names in FAMILIES.items():
        actions = names.split()
        if family == 'update':
            # The integration kit stages 0, 1 and 3 on both machines.
            # The three-cover fixtures run in capture.py on X3 only.
            actions += [g for g in groups if g.startswith('fixture-upd-')
                        and g.endswith(('-theme0', '-theme1', '-theme3'))]
        for action in actions:
            for board in ('x3', 'x4'):
                if action == 'back-clock' and board == 'x4':
                    continue
                for dark in (0, 1):
                    # On X3 these two actions have the same prepared card and steps.
                    if family == 'wake' and board == 'x3' and (dark, action) in ((0, 'mode7'), (1, 'overlay-missing')):
                        continue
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


def release_sd_ui(suite):
    """The separate X3 release list with NotoSans on the card. Keep group order for watches_start."""
    stock = {g['id']: g for g in suite['groups']}
    rotating = """reader reader-popups reader-text reader-status-book bookmarks toolbar files-open
        menu-screenshot transfer library home-theme-2 home-theme-3 dictionary files""".split()
    groups, cases = [], []
    for name in [*rotating, 'chapters-sd-ui-font', 'xtc-chapters-sd-ui-font', 'settings-root']:
        if name == 'settings-root':
            general = stock['general']
            if general['screens'][0]['steps'] or general['screens'][1]['id'] != 'settings':
                raise ValueError('Review the SD font Settings entry')
            group = dict(general, id=name, screens=general['screens'][1:2])
        else:
            group = stock[name].copy()
        group['rotates'] = name in rotating
        group['settings'] = dict(group.get('settings', {}), uiFontFamilyName='NotoSans')
        if 'sd-ui-font' not in group['fixture'].split('+'):
            group['fixture'] += '+sd-ui-font'
        groups.append(group)
        # Stock has both chapter lists. Keep one more light XTC run for three executions.
        if name == 'chapters-sd-ui-font':
            continue
        for orientation in range(4 if group['rotates'] else 1):
            for dark in range(1 if name == 'xtc-chapters-sd-ui-font' else 2):
                cases.append(f'sdui/x3-o{orientation}-d{dark}-{name}')
    return dict(groups=groups, cases=cases)


def inventory():
    """Every case of both machines. select() leaves out the machines that nobody asked for."""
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
HOST_SUITES = set("""boot_ui clipping_sync cmake dictionary_ui files1 files_border
font_installer font_manifest_reader home_ui
keyboard_oracle opds_client ota_policy plugin_catalog plugin_event_budget reader_children
reader_document_id reader_protection replay_ownership settings_border settings_store stack_routes text_golden
text_settings theme_oracle transfer_host ui_catalog ui_network ui_runtime ui_settings
ui_updates ui_utility web_wire""".split())
HOST_FILES = set("""rust/test/xp-ffi/tests/model_cell.rs
test/CMakeLists.txt test/family_border.py test/host-test-lanes.md test/popup_ports.py test/test_gate.py
test/test_board_features.py test/test_firmware_size.py
test/test_plugin_browse_list_index.py test/test_rust_display_features.py test/theme_ports.py
scripts/board_sizes.py scripts/board_sizes.tsv scripts/check_board_features.py
scripts/compare_firmware.py scripts/firmware_size_history.py scripts/gate.py scripts/rust_size.py
scripts/idiom.lock scripts/idiom_ratchet.py
scripts/rust_speed.py scripts/rust_speed.tsv scripts/rust_ports/ports.lock
scripts/rust_ports/dynamic.lock scripts/rust_ports/policy.txt scripts/rust_ports/fbf-compare.policy
scripts/rust_ports/fbf-compare.lock scripts/rust_ports/fbf-compare.dynamic.lock
scripts/check_cached_build.py scripts/pio_check.py scripts/reference_worktree.py test/no_crash_report.py test/test_build_cost_tools.py
test/ui_screens/core_set.json test/ui_screens/lane_set.json test/ui_screens/core_set.py test/ui_screens/network_heap.py
test/ui_screens/test_core_set.py test/ui_screens/test_network_heap.py
test/ui_screens/batch_proof.py test/ui_screens/test_batch_proof.py test/ui_screens/test_settled.py""".split())
# These UI tools plan cases, judge finished captures or test the harness. The store is not here: it decides which capture is used.
ORACLE_INPUTS = {'test/ui_updates/UiUpdateOracle.cpp', 'test/ui_updates/oracle_flags.py'}
# Direct and transitive test inputs of firmware sources, including guarded includes.
# test_reach.py checks includes, the Rust production walk and the build scripts.
TEST_INPUTS = (
    'test/image_golden/legacy/', 'test/notes/legacy/facade.rs', 'test/plugin_policy/edges/',
    'test/plugin_policy/scan/', 'test/reader_lifecycle/legacy_utils.inc', 'test/sdfont_legacy/',
    'test/settings_grid/Injection.h', 'test/support/StoreWire.h', 'test/sync_credentials/',
    'test/sync_extensions/sleep.rs', 'test/sync_golden/ProgressAdapter.inc',
    'test/sync_golden/bridge.rs', 'test/sync_golden/legacy/protocol.rs',
    'test/web_server/net_freeze/exchange/',
)
# Public test files that fixtures.py stages on the emulator's card.
FIXTURE_INPUTS = ('test/text_golden/fonts/', 'test/epubs/', 'test/page_image_pin/fixtures/')


def host_only(path):
    if path in ORACLE_INPUTS or path.startswith(FIXTURE_INPUTS):
        return False
    if path in HOST_FILES:
        return True
    if path.endswith('.md') and ('/' not in path or path.startswith(('docs/', '.agents/', 'scripts/'))):
        return True
    parts = path.split('/')
    return len(parts) >= 3 and parts[0] == 'test' and parts[1] in HOST_SUITES


def needs_reach(path):
    if not path.startswith('test/'):
        return not host_only(path)
    return path in ORACLE_INPUTS or path.startswith('test/ui_screens/firmware/') or path.startswith(TEST_INPUTS)


# Only the conventional out-of-line tests module and its children. The
# independent firmware walk in test_reach also catches a second route in.
RUST_TEST = re.compile(r'(rust/crates/[\w-]+/src/(?:\w+/)*?)tests(?:/\w+)*\.rs')


def rust_source(path, revision):
    if revision is None:
        file = HERE.parents[1] / path
        return file.read_text() if file.is_file() else None
    if git('ls-tree', '--full-tree', '--name-only', revision, '--', str(path)):
        return git('show', f'{revision}:{path}')
    return None


def rust_test(path, revisions):
    match = RUST_TEST.fullmatch(path)
    if not match:
        return False
    folder = Path(match[1])
    owner = folder / 'lib.rs' if folder.name == 'src' else folder.with_suffix('.rs')
    found = False
    for revision in revisions:
        text = rust_source(path, revision)
        if text is None:
            continue
        found = True
        # The translation scan reads Rust even inside cfg(test). Check
        # both ends: deleting the last use can change the firmware too.
        if re.search(r'\bSTR_\w+\b', text, re.ASCII):
            return False
        source = rust_source(folder / 'mod.rs', revision) or rust_source(owner, revision)
        if not source or not re.search(r'(?m)^#\[cfg\(test\)\]\n(?:pub(?:\([\w: ]+\))? )?mod tests;', source):
            return False
    return found


def shared_harness(path):
    if path in HOST_FILES:
        return False
    return path in ORACLE_INPUTS or path.startswith(FIXTURE_INPUTS + (
        'test/ui_screens/', 'test/panel_reference/', 'test/xtc_diff/', 'test/image_golden/',
        'scripts/generate_device_control_fixtures.py', 'scripts/gate_evidence.py',
        'scripts/gate_store.py',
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


SD_LIST_INPUTS = (
    'rust/crates/xp-ffi/src/app/epub/*', 'rust/crates/xp-ffi/src/app/scene/list*',
    'rust/crates/xp-ffi/src/app/reader*', 'rust/crates/xp-ffi/src/app/sleep*',
    'rust/crates/xp-ffi/src/ui_reader.rs', 'rust/crates/xp-ui/src/reader*',
    'rust/crates/xp-ui/src/boot/sleep*', 'rust/crates/xp-ui/src/list.rs',
    'rust/crates/xp-shape/src/list.rs', 'test/ui_screens/sd_list_replay.py',
)


def table(path, header):
    with path.open() as rows:
        if rows.readline().rstrip('\n') != header:
            raise ValueError(f'{path}: expected {header!r}')
        for number, line in enumerate(rows, 2):
            fields = line.rstrip('\n').split('\t')
            if len(fields) != len(header.split('\t')):
                raise ValueError(f'{path}:{number}: bad row')
            yield fields


def recorded(reach, costs):
    """Read core_set.py reach output. A repeat or part is not a different case."""
    seconds = {}
    for case, value in table(costs, 'case\tseconds'):
        price = float(value)
        if not math.isfinite(price) or price < 0 or case in seconds:
            raise ValueError(f'Invalid or repeated cost for {case}')
        seconds[case] = price
    hits = defaultdict(set)
    for status, case, function in table(reach, 'status\tcase\tfunction'):
        if not function or (status, bool(case)) not in [('reached', True), ('not reached', False)]:
            raise ValueError(f'Invalid reach row: {status} {case} {function}')
        cases = hits[function]
        if case:
            cases.add(re.sub(r'^c\d+\+', '', case).partition('+')[0])
    return hits, seconds


def cover(hits, seconds, groups, held):
    """First cover every (function, group), then fill up to three distinct cases."""
    extra = set()
    for function in sorted(hits):
        by_group = defaultdict(set)
        for case in hits[function]:
            by_group[groups[case]].add(case)
        for cases in by_group.values():
            if not cases.intersection(held) and not cases.intersection(extra):
                extra.add(min(cases, key=lambda n: (seconds[n], n)))
    for function in sorted(hits):
        cases = hits[function]
        missing = min(len(cases), core_set.REPEATS) - len(cases & (held | extra))
        if missing > 0:
            extra.update(sorted(cases - held - extra, key=lambda n: (seconds[n], n))[:missing])
    return extra


def explain(changed, maps, index, machines, revisions, notes):
    """Report unknown paths, stale mappings and group sizes on the planned machines."""
    mapped = set()
    reasons = []
    if None in maps:
        reasons.append('coverage map unavailable')
    unresolved = []
    shared = []
    for path in sorted(changed):
        groups = {g for table in maps if table for g in table.get(path, [])}
        if '*' in groups or shared_harness(path):
            shared.append(path)
        elif not groups and not host_only(path) and not rust_test(path, revisions):
            unresolved.append(path)
        for group in sorted(groups - {'*'}):
            if group.endswith('*'):
                matches = {key for key in index if not key.endswith('/') and key.startswith(group[:-1])}
                if matches:
                    mapped.update(matches)
                    continue
            if group not in index:
                reasons.append(f'unavailable group: {group}')
            else:
                mapped.add(group)
    if unresolved:
        reasons.append('unknown reach: ' + json.dumps(unresolved))
    if shared:
        reasons.append('shared inputs: ' + json.dumps(shared))
    for group in sorted(mapped):
        if index[group]:
            notes.append(f'mapped: {group} {len(index[group])}')
        else:
            notes.append(f'changed file, no case on {" ".join(machines)}: {group}')
    return ', '.join(reasons) or 'step'


def select(changed, maps, step, full=None, machines=DEFAULT_MACHINES, revisions=(None,),
           *, hits=None, seconds=None, wanted=(), mapped_only=False, x4_guards=False):
    """Maps explain unknown reach. Only recorded execution adds cases to cover."""
    declared = inventory()
    index = {group: core_set.on(cases, machines) for group, cases in declared.items()}
    if mapped_only:
        notes = []
        reason = explain(changed, maps, index, machines, revisions, notes)
        return 'mapped', reason, {}, notes
    universe = set().union(*index.values())
    guards = set(json.loads((HERE / 'guards.json').read_text()))
    if unknown := guards - set().union(*declared.values()):
        raise ValueError(f'undeclared guards: {sorted(unknown)}')
    guards = core_set.on(guards, [*machines, 'x4'] if x4_guards else machines)
    if full or any(fnmatchcase(path, pattern) for path in changed for pattern in SD_LIST_INPUTS):
        guards.update(core_set.on(core_set.SD_LIST_GUARDS, machines))
    data = json.loads((HERE / 'coverage.json').read_text())
    paired = paired_cases(changed, data, 'full', machines)
    parts = {'guard': sorted(guards)}
    if full:
        parts['reachable'] = sorted(universe - guards)
        parts['paired'] = paired
        return 'full', full, parts, []

    notes = []
    if hits is None:
        notes.append('No reach table. Using the core set for unknown reach.')
        hits = {}
    groups = {case: group for group, cases in declared.items() for case in cases}
    for case in (*exercise.CASES, *core_set.SD_LIST_GUARDS, *guard_pair.BARS):
        groups[case] = case.split('/')[0] + '/'
    if unknown := set(wanted) - groups.keys():
        raise ValueError(f'Unknown wanted cases: {sorted(unknown)}')
    recorded_cases = set().union(*hits.values())
    if outside := recorded_cases - groups.keys():
        notes.append(f'Outside the paired inventory: {sorted(outside)}')
        hits = {function: cases & groups.keys() for function, cases in hits.items()}
    if missing := (recorded_cases & groups.keys()) - set(seconds or ()):
        raise ValueError(f'Missing costs: {sorted(missing)}')

    held = guards.copy()

    def add(label, cases):
        parts[label] = sorted(set(cases) - held)
        held.update(parts[label])

    add('core', core_set.on(core_set.load(declared, step, machines), machines))
    add('lane', core_set.on(core_set.load_lanes(declared, step, machines), machines))
    add('paired', paired)
    if already := held.intersection(wanted):
        notes.append(f'Wanted cases in earlier sections: {sorted(already)}')
    add('wanted', wanted)
    add('cover', cover(hits, seconds, groups, held))
    notes.extend(f'unreached: {name}' for name in sorted(hits) if not hits[name])
    notes.append(f'Changed functions reached: {sum(bool(c & held) for c in hits.values())} of {len(hits)}')
    reason = explain(changed, maps, index, machines, revisions, notes)
    return 'core', reason, parts, notes


def paired_cases(changed, data, mode, machines):
    """Path matches for a focused case list. Steps and releases always take every pair."""
    selected = set()
    for row in data['paired']:
        if mode != 'cases' or any(fnmatchcase(path, pattern) for pattern in row['paths'] for path in changed):
            selected.update(row['cases'])
    if unknown := selected.difference(exercise.CASES):
        raise ValueError(f'Unknown paired cases: {sorted(unknown)}')
    return sorted(core_set.on(selected, machines))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('parent')
    parser.add_argument('candidate')
    parser.add_argument('step', type=int)
    parser.add_argument('--mapped', action='store_true', help='report affected screen groups only')
    parser.add_argument('--reach', type=Path, help='TSV from core_set.py reach on the recorded parent')
    parser.add_argument('--costs', type=Path, help='TSV with case and seconds columns')
    parser.add_argument('--wanted', type=Path, help='card cases, one ID per line, including any required X4 or bars')
    parser.add_argument('--machines', nargs='+', choices=MACHINES, default=DEFAULT_MACHINES,
                        help='base machines (default: x3). Wanted cases and recorded witnesses may add other machines')
    parser.add_argument('--x4-guards', action='store_true', help='include all X4 guards in a step')
    parser.add_argument('--full', metavar='REASON', help='force the real full matrix. Required before a release or RC')
    parser.add_argument('--sd-ui', type=Path, help='write X3 release SD font groups and case IDs as JSON')
    args = parser.parse_args()
    if args.x4_guards and (args.mapped or args.full is not None):
        parser.error('--x4-guards is for steps only')
    if args.mapped and any((args.reach, args.costs, args.wanted, args.full is not None, args.sd_ui)):
        parser.error('--mapped cannot be combined with --reach, --costs, --wanted, --full or --sd-ui')
    if args.step < 0 or args.full == '':
        parser.error('use a nonnegative step and a nonempty reason')
    if args.sd_ui and (not args.full or 'x3' not in args.machines):
        parser.error('--sd-ui requires --full with X3')
    try:
        parent, candidate = revision(args.parent), revision(args.candidate)
        paths = git('diff', '--no-renames', '--name-only', '-z', parent, candidate, '--')
        changed = set(paths.split('\0')) - {''}
        if bool(args.reach) != bool(args.costs):
            parser.error('give --reach and --costs together')
        if args.full and (args.reach or args.wanted):
            parser.error('--reach and --wanted are for steps only')
        if not args.mapped and not args.full and not args.reach and any(
                Path(path).suffix.lower() in ('.c', '.cpp', '.cc', '.h', '.hpp', '.inc', '.rs', '.s') and needs_reach(path)
                for path in changed):
            parser.error('source changes need --reach and --costs')
        hits, seconds = recorded(args.reach, args.costs) if args.reach else (None, None)
        wanted = args.wanted.read_text().splitlines() if args.wanted else []
        local = mapped_groups(json.loads((HERE / 'coverage.json').read_text()))
        mode, reason, parts, notes = select(changed, [coverage(parent), coverage(candidate), local],
                                            args.step, args.full, args.machines, (parent, candidate),
                                            hits=hits, seconds=seconds, wanted=wanted, mapped_only=args.mapped,
                                            x4_guards=args.x4_guards)
        if args.sd_ui:
            save(args.sd_ui, release_sd_ui(core_set.suite()))
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))
    print(mode, reason)
    print('# Base machines:', *args.machines)
    if mode == 'full':
        print('# Run the release supplements as well.')
    for note in notes:
        print('#', note)
    if mode == 'mapped':
        return
    for label, names in parts.items():
        print(f'[{label}] {len(names)}')
        for script in sorted({runner(n) for n in names}):
            some = [n for n in names if runner(n) == script]
            if script != 'capture.py':
                print(f'# runner: {script} for the next {len(some)}')
            print(*some, sep='\n')
    if mode == 'full':
        print('# Additional pairs: guard_pair.py', *sorted(core_set.on(guard_pair.BARS, args.machines)))
        if 'x3' in args.machines:
            print('# X3 SD font supplement:', args.sd_ui or 'use --sd-ui FILE for the release list')
        print('# Release supplements: picture_recovery.py, presentation_faults.py and plugin_toast.py')
        return
    option = [] if args.machines == DEFAULT_MACHINES else ['--machines', *args.machines]
    print('# After a change of picture decoding, the pixel cache or a dictionary screen: picture_recovery.py', *option)
    print('# After a change of a page kept for a popup, screenshot feedback or sleep: presentation_faults.py', *option)
    toasts = sorted({name.split('-all-')[0] for name in json.loads((HERE / 'plugin_toast.golden.json').read_text())})
    print('# In every step also run on the candidate: plugin_toast.py', *option, '--cases', *toasts)


if __name__ == '__main__':
    main()
