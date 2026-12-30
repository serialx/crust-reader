"""Published CrossPoint 2.1.0 X3 profile. Classify stock cases or capture one.

    python3 test/reference/crosspoint.py classify
    python3 test/reference/crosspoint.py capture CASE BIN EMULATOR_IDENTITY NEW_DIR --slots 1 2 3 [--image-sha256 DIGEST]
    python3 test/reference/crosspoint.py compare CRUST_RECEIPTS

Candidates have portable inputs. Compare named pictures before accepting a
screen. Raw published.json uses null for unavailable heap and SDK requests.
Controller windows are half-open offsets in the complete physical sequence.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess

import recording as rec
from recording import capture, contracts, core_set, receipts, themes
import fixtures
import guard_pair
import select_cases
import stored_card

IMAGE = '84a98c7ec30b6577f15c9fa8dd83304b46952bff47e941ff794d428dc3021cb0'

# Activity constructor names in 2.1.0:src/activities. An activity can
# exist upstream but need a fixture to enter it on this particular board.
ACTIVITIES = set("""
About BleSettings BmpViewer Boot ButtonRemap CalibreConnect ClearCache
ClipSelection ClockSettings ClockSync Confirmation Crash CrossPointWebServer
Details DictionaryDefinition DictionaryWordSelect EpubReader EpubReaderBookmarks
EpubReaderChapterSelection EpubReaderClippings EpubReaderFootnoteSelect
EpubReaderMenu EpubReaderPercentSelection FileBrowser FontDownload FrontlightPanel
FullScreenMessage Home HomeButtonSettings KeyboardEntry KeyboardLayouts KOReaderAuth
KOReaderSettings KOReaderSync LanguageSelect Library NetworkModeSelection
OpdsBookBrowser OpdsServerList OpdsSettings OtaUpdate PluginCatalog PluginHubInstall
QrDisplay SdFirmwareUpdate Settings SettingsList Sleep SleepTimeoutInterval StatusBarSettings
TextSettings TimezonePicker UsbDrive WifiSelection XtcReader XtcReaderChapterSelection
""".split())


def supplemental(suite):
    """Published-image guards outside the stock coverage and step 57 matrices."""
    home = receipts.read(rec.HERE / 'roundedraff-home-clock.json')
    preview = next(g for g in suite['groups'] if g['id'] == 'draw-sd-preview')
    percentage = dict(preview, id='draw-sd-preview-percentage',
                      settings=dict(preview['settings'], statusBarBattery=1, hideBatteryPercentage=0))
    return [home, percentage]


def stock():
    names = sorted(n for group in select_cases.inventory().values() for n in group if n.startswith('x3-'))
    cases = dict(receipts.selections(names))
    for group in supplemental(core_set.suite()):
        cases[themes.case_name(group, 'x3', 0, 0)] = (group, 'x3', 0, 0)
    return cases


def classify(suite, selection):
    group, machine, orientation, dark = selection
    watch = capture.watches_start(suite, group, orientation, dark)
    steps = capture.steps_for(group, machine, watch)
    blockers = []
    if group.get('fixture', '').startswith('entry-'):  # fixtures.prepare_base writes ui-oracle-case.txt
        blockers.append('ui_oracle')
    if group.get('fault'):
        blockers.append('fault:' + group['fault'])
    if group.get('theme') == 4:  # plain stored 4 falls back to Lyra, injected Grid needs GDB
        blockers.append('grid')
    assertions = [s for s in steps if s.startswith('expect-log:')]
    if assertions:
        blockers.append('expect-log')
    activities = {s['activity'] for s in group['screens'] if machine in s.get('machines', ['x3', 'x4'])}
    blockers.extend('activity:' + a for a in sorted(activities - ACTIVITIES))
    waits = [s for s in steps if s == 'ready' or s.startswith('wait-log:')]
    # Stock log checks in capture.summarize and capture.main are stronger
    # than a picture comparison. List the lost evidence even for candidates.
    checks = []
    if group['id'].startswith('draw-sd-'):
        checks.append('ui-font')
    if group['id'] == 'bookmarks':
        checks.append('bookmark-repaint')
    if group['id'] in ('reader-index-failed', 'draw-overlay', 'draw-reader-overlay'):
        checks.append('screenshot-log')
    if 'Sleep' in activities:
        checks.append('sleep-complete')
    if watch and group.get('awake'):
        checks.append('awake')
    # The other log patterns also exist upstream, often at debug level.
    crust_logs = [s for s in waits + assertions if 'bands=' in s or s.startswith(
        ('wait-log:left out: out of memory', 'expect-log:Rejected '))]
    return dict(blockers=blockers, waits=waits, assertions=assertions, crust_logs=crust_logs, log_checks=checks,
                theme_probe=themes.initial(group) is not None)


def release_steps(steps):
    # Replace the whole startup barrier (including ready on watched cards).
    # Keep explicit guest delays, input edges, screen waits and quiet periods.
    if any(s.startswith(('expect-log:', 'heap:')) for s in steps):
        raise ValueError('cannot reproduce assertions or heap probes')
    first = next(i for i, s in enumerate(steps) if s.startswith('mark:before-'))
    if not first or any(s != 'ready' and not s.startswith(('wait-log:', 'wait-quiet:')) for s in steps[:first]):
        raise ValueError('unexpected startup sequence')
    return ['wait:10', 'wait-quiet:2'] + [
        'wait-quiet:3' if s.startswith('wait-log:') else s for s in steps[first:]]


def check_image(image, identity, image_sha256=IMAGE):
    if capture.sha(image) != image_sha256:
        if image_sha256 != IMAGE:
            raise ValueError(f'expected BIN SHA-256 {image_sha256}')
        raise ValueError('expected published CrossPoint 2.1.0 X3/X4 BIN')
    if rec.digest(rec.encode(rec.emulator(identity))) != rec.EMULATOR:
        raise ValueError('wrong emulator identity')
    for key in ('cli', 'qemu', 'wire_plugin'):
        if capture.sha(Path(identity[key])) != identity[key + '_sha256']:
            raise ValueError(f'{key} hash mismatch')


def observations(case, contract):
    rows = capture.records(case / 'run/run.jsonl')
    if rows[0]['elf'] is not None or not rows[-1].get('ok'):
        raise ValueError('expected completed run without ELF')
    if any(r.get('input_quiet_reached') is False for r in rows):
        raise ValueError('input quiet timeout')
    marks = {r['name']: r['panel_refreshes'] for r in rows if r.get('step') == 'mark'}
    shots = {r['name']: capture.sha(case / 'run' / r['file']) for r in rows if r.get('step') == 'shot'}
    names = [s['id'] for s in contract['screens']]
    if list(shots) != names:
        raise ValueError('unexpected picture sequence')
    # Release logging omits SDK calls. Preserve physical waveforms, including
    # startup and any repaints between screen windows, without guessing calls.
    cs, _, count = guard_pair.wire(case / 'wire')
    trace = (case / 'panel.trace').read_text().splitlines()
    modes = [re.sub(r' start_ns=\d+', '', m[0]) for line in trace
             if (m := re.search(r'uc8[12]79_refresh .*', line))]
    if count != len(modes) or count != rows[-1]['metrics']['panel_refreshes']:
        raise ValueError('incomplete controller trace')
    windows = [(name, marks['before-' + name], marks['after-' + name]) for name in names]
    if any(not 0 <= start <= end <= count for _, start, end in windows):
        raise ValueError('invalid panel window')
    return dict(shots=shots, panel=dict(cs=cs, refreshes=count, requests=None),
                refresh=dict(controller=modes, windows=windows), heap=None)


def record(name, image, identity, out, slots, image_sha256=IMAGE):
    suite = core_set.suite()
    selection = stock().get(name)
    if not selection:
        raise ValueError(f'not a stock X3 case: {name}')
    blockers = classify(suite, selection)['blockers']
    if blockers:
        raise ValueError(f'{name} requires {", ".join(blockers)}')
    check_image(image, identity, image_sha256)
    contract = contracts.expected_contract(suite, *selection)
    steps = release_steps(contract['steps'])
    case = out.resolve() / name
    config = case / 'config'
    case.mkdir(parents=True)
    config.mkdir()
    for path, contents in contract['configs'].items():
        capture.save(config / path, contents)
    puts = [(p, '/.crosspoint') for p in sorted(config.iterdir())] + fixtures.prepare(case, contract['fixture'])
    script = case / 'steps.txt'
    script.write_text('\n'.join(steps) + '\n')
    seed = case / 'input.img'
    quiet = contract['input_quiet_ms']
    pace = capture.pacing(False, quiet)
    cmd = [identity['cli'], 'run', str(image), '--machine', 'x3', '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', capture.RTC, '--input-quiet', str(quiet), '--timeout', '120',
           '--out', str(case / 'run'), '--script', str(script), '--qemu-arg=-trace', '--qemu-arg=uc8279_refresh',
           '--qemu-arg=-D', '--qemu-arg=' + str(case / 'panel.trace'), '--settle', str(pace['settle_ms']),
           '--panel-idle', str(pace['panel_idle_ms']), '--sd', str(seed), '--qemu-arg=-plugin',
           f"--qemu-arg={identity['wire_plugin']},out={case}/wire"]
    cmd.extend(capture.gauge_args(contract.get('gauge')))
    if 'panel' in contract:
        cmd.extend(capture.PANELS[contract['panel']][1])
    initial = stored_card.seed(identity['cli'], seed, puts)
    if initial != {f['destination']: f['sha256'] for f in contract['staged']}:
        raise ValueError('seed mismatch')
    with receipts.slot(slots), (case / 'stdout.jsonl').open('w') as stdout:
        subprocess.run(cmd, stdout=stdout, check=True)
    seed.unlink()
    evidence = observations(case, contract)
    card = stored_card.record(case)
    (case / 'run/card.img').unlink()
    capture.save(case / 'published.json', dict(case=name, image=image_sha256, emulator=rec.emulator(identity),
                                               **rec.wire_diagnostics(identity),
                                               contract=contract, steps=steps, seed=initial, card=card, **evidence))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    verbs = parser.add_subparsers(required=True, dest='verb')
    verbs.add_parser('classify')
    verbs.add_parser('compare').add_argument('directory', type=Path)
    retire = verbs.add_parser('retire')
    retire.add_argument('causes', nargs='+')
    retire.add_argument('--proof', type=Path)
    run = verbs.add_parser('capture')
    run.add_argument('case')
    run.add_argument('--image-sha256', default=IMAGE, help='expected BIN SHA-256 (default: published 2.1.0)')
    for arg in ('image', 'identity', 'out'):
        run.add_argument(arg, type=Path)
    run.add_argument('--slots', type=int, nargs='+', required=True, choices=range(1, receipts.POOL + 1))
    args = parser.parse_args()
    if args.verb == 'classify':
        suite = core_set.suite()
        for name, selection in stock().items():
            print(json.dumps(dict(case=name, **classify(suite, selection))))
    elif args.verb in ('compare', 'retire'):
        import published
        try:
            if args.verb == 'retire':
                return published.retire(IMAGE, set(args.causes), args.proof)
            return published.compare(args.directory, IMAGE)
        except (ValueError, OSError, KeyError, TypeError, IndexError) as exc:
            parser.error(str(exc))
    else:
        try:
            record(args.case, args.image, json.loads(args.identity.read_text()), args.out, args.slots,
                   args.image_sha256)
        except (ValueError, OSError, subprocess.CalledProcessError) as exc:
            parser.error(str(exc))


if __name__ == '__main__':
    raise SystemExit(main())
