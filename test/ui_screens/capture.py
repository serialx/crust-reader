#!/usr/bin/env python3
"""Capture a declared UI matrix with the pinned eink-qemu; no device access."""
import argparse
import hashlib
import json
import re
import shutil
import subprocess
import time
from pathlib import Path

import themes

HERE = Path(__file__).resolve().parent


def sha(path):
    h = hashlib.sha256()
    with open(path, 'rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def save(path, value):
    path.write_text(json.dumps(value, indent=2) + '\n')


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def activity_at(console, timestamp):
    """Track live activity instances; returning parents do not log another enter."""
    active = []
    for row in console:
        if row['t'] > timestamp:
            break
        line = row['line']
        if line.startswith('ESP-ROM:'):
            active.clear()
        match = re.search(r'(Entering|Exiting) activity: (.+)', line)
        if not match:
            continue
        action, name = match.groups()
        if action == 'Entering':
            active.append(name)
        elif name in active:
            # Replacement can destroy a suspended parent before its child.
            del active[len(active) - 1 - active[::-1].index(name)]
        else:
            raise ValueError(f'Activity exit without enter at {row["t"]}: {name}')
    return active[-1] if active else None


def steps_for(group, machine):
    steps = [] if group.get('boot') else ['ready']
    for screen in group['screens']:
        if machine not in screen.get('machines', ['x3', 'x4']):
            continue
        steps.append('mark:before-' + screen['id'])
        navigation = screen['steps'].get(machine, []) if isinstance(screen['steps'], dict) else screen['steps']
        for step in navigation:
            if group.get('rotates') and step.startswith('press:'):
                steps.append('wait-quiet:1')
            steps.append(step)
            if step == 'wait-log:Page render':
                steps.append('wait-quiet:2')
            if group.get('input_quiet_ms') == 0 and step.startswith('press:'):
                steps.append('wait-quiet:1')
        # A quiet panel can still show the scan or the saved notice. Each
        # wait-log advances past its match, starting at the last button.
        if screen['id'] in ('reader-sync', 'clock-sync-wifi'):
            steps.extend(['wait-log:Wi-Fi bands=', 'wait-log:Wi-Fi bands='])
        elif screen['id'] == 'clipping-save':
            steps.extend(['wait-log:Reader action popup bands=', 'wait-log:Rendered page in'])
        elif machine == 'x3' and screen['id'] in ('xtc-page', 'xtc-visit-page'):
            # The first X3 page can look final between passes of the half refresh.
            steps.append('wait-log:Rendered page')
        elif screen['activity'] == 'Sleep':
            # Quiet between cover passes is not completion (main.cpp enterDeepSleep).
            steps.append('wait-log:Entering deep sleep')
        if not group.get('boot'):
            steps.append('wait-quiet:1')
        steps.extend(['shot:' + screen['id'], 'mark:after-' + screen['id']])
    return steps


def check_viewer_png(path):
    from io import BytesIO
    from PIL import Image
    from fixtures import viewer_pattern

    # The error page also reports BmpViewer. Check the centered, unscaled pixels in either polarity.
    with Image.open(path) as panel, Image.open(BytesIO(viewer_pattern())) as pattern:
        x, y = (panel.width - pattern.width) // 2, (panel.height - pattern.height) // 2
        body = panel.crop((x, y, x + pattern.width, y + pattern.height)).convert('L')
        inverted = panel.getpixel((0, 0)) < 128
        if body.point(lambda v: 255 if (v >= 128) != inverted else 0).tobytes() != pattern.tobytes():
            raise RuntimeError(f'{path}: expected centered pattern.png')


def check_bookmark_save(console):
    # The first page opens the book. Count only paints between the save and the next menu.
    pages = None
    for row in console:
        line = row['line']
        if 'Toggle bookmark at spine' in line:
            pages = 0
        elif pages is not None:
            if 'Entering activity: EpubReaderMenu' in line:
                break
            if 'Rendered page in ' in line:
                pages += 1
    if pages != 1:
        raise RuntimeError(f'Expected one page after bookmark save, got {pages}')


# The ROM probe and the app logger share the USB console. A timestamped
# diagnostic can supply a newline in the middle of an SDK print.
INTERRUPTED_LINE = re.compile(r'(\[[^\[]*)\[[0-9]+\] \[(?:DBG|INF|ERR)\] \[\w+\] [^\[\]]+')
SDK_REFRESH = re.compile(
    r'\[SSD1677\] (?:FULL|HALF|FAST) refresh [0-9]+ms \(ctrl2=0x[0-9a-f]{1,2}(?:, seq)?\)'
    r'|\[EPD\] (?:displayBuffer mode=[012] off=[01]|displayGrayBuffer|displayWindow [0-9]+,[0-9]+ [0-9]+x[0-9]+)'
)


def refresh_rows(console):
    """Join only adjacent fragments that restore an entire SDK record."""
    rows = []
    for row in console:
        interrupted = INTERRUPTED_LINE.fullmatch(rows[-1]['line']) if rows else None
        if interrupted:
            joined = interrupted[1] + row['line']
            if SDK_REFRESH.fullmatch(joined):
                # As for an intact record, use the time its newline arrived.
                rows[-1] = dict(row, line=joined)
                continue
        rows.append(row)
    return rows


def summarize(run, group, machine, probe=None):
    rows = records(run / 'run.jsonl')
    console = records(run / 'console.jsonl')
    refresh_console = refresh_rows(console)
    if group['id'] == 'bookmarks':
        check_bookmark_save(console)
    by_name = {r['name']: r for r in rows if r.get('step') in ('mark', 'shot')}
    trace_path = run.parent / 'panel.trace'
    waveforms = [line[line.index('uc8279_refresh '):] for line in trace_path.read_text().splitlines()
                 if 'uc8279_refresh ' in line] if trace_path.exists() else []
    result = []
    for screen in group['screens']:
        if machine not in screen.get('machines', ['x3', 'x4']):
            continue
        sid = screen['id']
        before, shot, after = (by_name[k] for k in ('before-' + sid, sid, 'after-' + sid))
        if sid == 'png-viewer':
            check_viewer_png(run / shot['file'])
        if screen['activity'] == 'Sleep' and not any(
                before['t'] <= r['t'] <= shot['t'] and 'Entering deep sleep' in r['line'] for r in console):
            raise RuntimeError(f'{run}/{sid}: sleep completion missing before capture')
        logs = [r['line'] for r in refresh_console if before['t'] <= r['t'] <= after['t']]
        activity = activity_at(console, shot['t'])
        refresh = []
        controller_modes = []
        controller_logs = logs
        if machine == 'x4' and screen['activity'] == 'Boot':
            # Boot is photographed before normal readiness. Its completed refresh
            # log can be drained after the final mark; this case has one paint.
            controller_logs = [r['line'] for r in refresh_console if r['t'] >= before['t']]
        for line in logs:
            match = re.search(r'\[EPD\] displayBuffer mode=(\d+)', line)
            if match:
                refresh.append(['full', 'half', 'fast'][int(match[1])])
            elif '[EPD] displayGrayBuffer' in line:
                refresh.append('grayscale')
            elif '[EPD] displayWindow' in line:
                refresh.append('window')
        for line in controller_logs:
            match = re.search(r'\[SSD1677\] (FULL|HALF|FAST) refresh .*?(\(ctrl2=.*)', line)
            if match:
                controller_modes.append(match[1].lower() + ' ' + match[2])
        if machine == 'x3' and waveforms:
            controller_modes = waveforms[before['panel_refreshes']:after['panel_refreshes']]
        if machine == 'x4' and screen['activity'] == 'Boot':
            if len(controller_modes) != after['panel_refreshes'] - before['panel_refreshes']:
                raise RuntimeError(f'{run}: boot controller log/count mismatch')
        result.append({'id': sid, 'activity_observed': activity, 'activity_expected': screen['activity'],
                       'image': str((run / shot['file']).relative_to(run.parent.parent)),
                       'png_sha256': sha(run / shot['file']), 'pixels_sha256': shot['pixels_sha256'],
                       'size': shot['size'], 'refresh_requests': refresh,
                       'controller_refreshes': controller_modes,
                       'refresh_source': 'SDK API logs plus ' + ('UC8279 panel trace' if machine == 'x3' else 'SSD1677 driver logs'),
                       'panel_refreshes': after['panel_refreshes'] - before['panel_refreshes'],
                       'panel_refresh_ms': round(after['panel_refresh_ms'] - before['panel_refresh_ms'], 3),
                       'host_seconds': round(after['t'] - before['t'], 3),
                       'guest_ms': after['guest_ms'] - before['guest_ms']})
    first = result[0]
    after = by_name['after-' + first['id']]
    startup_logs = [r['line'] for r in refresh_console if r['t'] <= after['t']]
    startup_requests, startup_modes = [], []
    for line in startup_logs:
        match = re.search(r'\[EPD\] displayBuffer mode=(\d+)', line)
        if match:
            startup_requests.append(['full', 'half', 'fast'][int(match[1])])
        elif '[EPD] displayGrayBuffer' in line:
            startup_requests.append('grayscale')
        elif '[EPD] displayWindow' in line:
            startup_requests.append('window')
    if machine == 'x3':
        startup_modes = waveforms[:after['panel_refreshes']]
        if len(startup_modes) != after['panel_refreshes']:
            raise RuntimeError(f'{run}: incomplete startup controller trace')
    else:
        lines = [r['line'] for r in refresh_console] if first['activity_expected'] == 'Boot' else startup_logs
        for line in lines:
            match = re.search(r'\[SSD1677\] (FULL|HALF|FAST) refresh .*?(\(ctrl2=.*)', line)
            if match:
                startup_modes.append(match[1].lower() + ' ' + match[2])
    first['startup'] = {'refresh_requests': startup_requests, 'controller_refreshes': startup_modes,
                        'panel_refreshes': after['panel_refreshes']}
    if probe:
        themes.observe(rows, probe, group, result, refresh_console)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=['x3', 'x4'], default=['x3', 'x4'])
    p.add_argument('--orientations', nargs='+', type=int, choices=range(4), default=list(range(4)))
    p.add_argument('--dark', nargs='+', type=int, choices=[0, 1], default=[0, 1])
    p.add_argument('--themes', nargs='+', type=int, choices=range(5))
    p.add_argument('--groups', nargs='+')
    p.add_argument('--font-dir', type=Path, help='optional font families copied to each isolated card')
    p.add_argument('--gdb', type=Path, default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    args = p.parse_args()
    from contracts import executable_identity, expected_contract, validate_recording
    suite = json.loads((HERE / 'screens.json').read_text())
    groups = [g for g in themes.variants(suite, args.themes) if not args.groups or g['id'] in args.groups]
    if args.groups and set(args.groups) - {g['id'] for g in suite['groups']}:
        p.error('Unknown group')
    if not groups:
        p.error('Selection contains no declared cases')
    probe = None
    identity = json.loads(args.emulator_identity.read_text())
    for key in ['cli', 'qemu']:
        if sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    build = args.build.resolve()
    artifacts = {name: sha(build / name) for name in ['firmware.bin', 'firmware.elf', 'partitions.bin', 'bootloader.bin']}
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    meta = {'schema': 2, 'status': 'running', 'suite_sha256': sha(HERE / 'screens.json'),
            'harness_sha256': {name: sha(HERE / name) for name in
                               ['capture.py', 'contracts.py', 'fixtures.py', 'fault.py', 'themes.py', 'screens.json']},
            'xtc_fixture_sha256': sha(HERE.parent / 'xtc_diff/generate.py'),
            'emulator': identity, 'executable_identity': executable_identity(identity), 'artifacts': artifacts,
            'build': str(build), 'rtc': '2026-01-01T09:00:00', 'sleep': 'off', 'turbo': False,
            'ghosting': False, 'input_quiet_ms': 200, 'runs': [],
            'font_files': {str(path.relative_to(args.font_dir)): sha(path)
                           for path in sorted(args.font_dir.rglob('*')) if path.is_file()} if args.font_dir else {}}
    save(out / 'manifest.json', meta)
    started = time.monotonic()
    try:
        for machine in args.machines:
            for orientation in args.orientations:
                for dark in args.dark:
                    for group in groups:
                        if orientation and not group.get('rotates', False):
                            continue
                        if machine not in group.get('machines', ['x3', 'x4']):
                            continue
                        name = themes.case_name(group, machine, orientation, dark)
                        case = out / name
                        case.mkdir()
                        config = case / 'config'
                        config.mkdir()
                        settings = dict(suite['settings'], orientation=orientation, screenInverted=dark)
                        settings.update(group.get('settings', {}))
                        save(config / 'settings.json', settings)
                        save(config / 'state.json', {'showBootScreen': True})
                        for filename, contents in group.get('config_files', {}).items():
                            save(config / filename, contents)
                        from fixtures import prepare
                        assets = prepare(case, group.get('fixture', 'empty'))
                        if args.font_dir:
                            fonts = case / 'assets' / '.fonts'
                            shutil.copytree(args.font_dir, fonts)
                            assets.append((fonts, '/'))
                        script = case / 'steps.txt'
                        script.write_text('\n'.join(steps_for(group, machine)) + '\n')
                        observe = themes.initial(group) is not None
                        if observe:
                            if probe is None:
                                probe = themes.resolve(build, args.gdb)
                            steps = themes.instrument(steps_for(group, machine), probe)
                            script = case / 'observed.txt'
                            script.write_text('\n'.join(steps) + '\n')
                        input_quiet = group.get('input_quiet_ms', meta['input_quiet_ms'])
                        cmd = [identity['cli'], 'run', str(build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
                               '--sleep', 'off', '--rtc', meta['rtc'], '--input-quiet',
                               str(input_quiet),
                               '--timeout', '90', '--out', str(case / 'run'),
                               '--script', str(script), '--qemu-arg=-trace', '--qemu-arg=uc8279_refresh']
                        cmd.extend(['--qemu-arg=-D', '--qemu-arg=' + str(case / 'panel.trace')])
                        if group.get('boot'):
                            cmd.extend(['--settle', '0', '--panel-idle', '0'])
                        for path in sorted(config.iterdir()):
                            cmd.extend(['--put', str(path) + '=/.crosspoint'])
                        for asset, target in assets:
                            cmd.extend(['--put', str(asset) + '=' + target])
                        print(name, flush=True)
                        tick = time.monotonic()
                        with (case / 'stdout.jsonl').open('w') as stdout, (case / 'stderr.log').open('w') as stderr:
                            grid = group.get('theme') == 4
                            if group.get('fault') or grid:
                                from fault import run_with_breakpoint
                                code = run_with_breakpoint(cmd, build, case, stdout, stderr, args.gdb, group.get('fault'), grid=grid)
                            else:
                                code = subprocess.run(cmd, stdout=stdout, stderr=stderr).returncode
                        entry = {'name': name, 'machine': machine, 'orientation': orientation, 'dark': dark,
                                 'group': group['id'], 'artifact_dir': name, 'command': cmd, 'exit_code': code,
                                 'host_seconds': round(time.monotonic() - tick, 3), 'screens': []}
                        meta['runs'].append(entry)
                        if code:
                            raise RuntimeError(f'{name} failed: see {case}')
                        if observe:
                            entry['theme_probe'] = probe
                        entry['screens'] = summarize(case / 'run', group, machine, entry.get('theme_probe'))
                        entry['input_idle_timeouts'] = [r for r in records(case / 'run/run.jsonl')
                                                        if r.get('input_quiet_reached') is False]
                        entry['input_sha256'] = {str(path.relative_to(case)): sha(path)
                                                 for folder in [config, case / 'assets']
                                                 for path in sorted(folder.rglob('*')) if path.is_file()}
                        entry['script_sha256'] = sha(case / 'steps.txt')
                        entry['contract'] = expected_contract(suite, group, machine, orientation, dark, meta['font_files'])
                        validate_recording(case, entry, entry['contract'])
                        for screen in entry['screens']:
                            if screen['activity_observed'] != screen['activity_expected']:
                                raise RuntimeError(f'{name}/{screen["id"]}: expected {screen["activity_expected"]}, '
                                                   f'observed {screen["activity_observed"]}')
                            if machine == 'x3' and len(screen['controller_refreshes']) != screen['panel_refreshes']:
                                raise RuntimeError(f'{name}/{screen["id"]}: incomplete controller trace')
                        save(out / 'manifest.json', meta)
        if not meta['runs']:
            raise ValueError('Selection contains no declared cases')
        meta['status'] = 'passed'
    except BaseException as error:
        meta['status'] = 'failed'
        meta['error'] = str(error)
        raise
    finally:
        meta['host_seconds'] = round(time.monotonic() - started, 3)
        save(out / 'manifest.json', meta)


if __name__ == '__main__':
    main()
