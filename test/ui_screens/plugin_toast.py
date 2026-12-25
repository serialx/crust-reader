#!/usr/bin/env python3
"""Capture plugin toasts in the pinned eink-qemu, after a join and before sleep.

Two synthetic plugins queue events. A loopback server answers their requests
one guest millisecond later (guest-http) and all other traffic is blocked, so
guest times can be compared between two builds. Each case opens a screen with the steps, fixture and
settings of a group in screens.json, then joins a virtual open AP or holds
Power. The run fails unless every expected toast was drawn after its own
request and before the next one.

result.json holds what two builds must share: requests, refresh requests and
plugin log lines in guest order, controller modes, pictures and a digest of
the ordered panel bytes. A case with an entry in plugin_toast.golden.json must
also give those refreshes, panel bytes and last picture. No device, account or public network is used. Use
eink-qemu 0.10.1 or later and the ui_oracle build.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / 'panel_reference')]
import capture  # noqa: E402
import fault  # noqa: E402
import fixtures  # noqa: E402
import picture_recovery as recovery  # noqa: E402
import reference  # noqa: E402
from opds_download import DEFAULT_PORT, resolve_port  # noqa: E402

AP = 'PICSimLabWifi'
# name: (group in screens.json, number of its screens to open, activity on
# top at the trigger, trigger). sleep holds Power on that screen. join ends in
# the Wi-Fi picker, which joins the saved network by itself. pick selects the
# first row by hand. join-sleep sleeps once the join has emptied the queues.
CASES = {
    'join-settings': ('wifi', 1, 'WifiSelection', 'pick'),
    'join-transfer': ('transfer', 2, 'WifiSelection', 'join'),
    'join-calibre': ('calibre', 1, 'WifiSelection', 'join'),
    'join-plugins': ('plugins', 4, 'WifiSelection', 'join'),
    'join-ota': ('ota', 1, 'WifiSelection', 'join'),
    'join-sync': ('reader-sync', 1, 'WifiSelection', 'join'),
    'sleep-wifi': ('wifi', 1, 'WifiSelection', 'sleep'),
    'sleep-transfer': ('transfer', 2, 'CrossPointWebServer', 'join-sleep'),
    'sleep-details': ('fixture-details-plain', 1, 'Details', 'sleep'),
    'sleep-home': ('plugins', 1, 'Home', 'sleep'),
    'sleep-opds-servers': ('opds', 1, 'OpdsServerList', 'sleep'),
    'sleep-opds': ('fixture-opds-browse', 1, 'OpdsBookBrowser', 'sleep'),
    'sleep-hub': ('fixture-hub-done', 1, 'PluginHubInstall', 'sleep'),
    'sleep-plugins': ('plugins', 2, 'PluginCatalog', 'sleep'),
    'sleep-koreader': ('koreader', 2, 'KOReaderSettings', 'sleep'),
    'sleep-sync': ('fixture-kosync-result', 1, 'KOReaderSync', 'sleep'),
    'sleep-menu': ('reader', 2, 'EpubReaderMenu', 'sleep'),
    'sleep-list': ('general', 3, 'Settings', 'sleep'),
    'sleep-update': ('fixture-upd-ota-2-theme0', 1, 'OtaUpdate', 'sleep'),
    'sleep-keyboard': ('library-search', 1, 'KeyboardEntry', 'sleep'),
    'sleep-qr': ('qr', 1, 'QrDisplay', 'sleep'),
    'sleep-text': ('reader-text', 1, 'TextSettings', 'sleep'),
    'sleep-crash': ('crash', 1, 'Crash', 'sleep'),
    'sleep-page': ('reader', 1, 'EpubReader', 'sleep'),
    # Dialogs over a list, over a book page and over nothing.
    'sleep-interval': ('display', 8, 'SleepTimeoutInterval', 'sleep'),
    'sleep-percent': ('percent', 1, 'EpubReaderPercentSelection', 'sleep'),
    'sleep-confirm': ('library-remove', 1, 'Confirmation', 'sleep'),
    'sleep-xtc-gray': ('xtc-gray', 1, 'XtcReader', 'sleep'),
    'sleep-xtc-gray-full': ('xtc-gray-full', 1, 'XtcReader', 'sleep'),
    'sleep-xtc-gray-font': ('xtc-gray-font', 1, 'XtcReader', 'sleep'),
}
# The gray page of a C3 board is the largest thing a toast must read again
# while Wi-Fi holds its memory. A page of 528x792 and an interface font from
# the card leave less. name: (group to start from, fixture, more settings).
GROUPS = {
    'xtc-gray-full': ('xtc-gray', 'xtc-gray-full', {}),
    'xtc-gray-font': ('xtc-gray', 'xtc-gray+sd-ui-font', {'uiFontFamilyName': 'NotoSans'}),
}
GOLDEN = HERE / 'plugin_toast.golden.json'
# With plugins on, Home has a Plugins row before Transfer.
AFTER_PLUGINS = ('transfer', 'calibre')
# Transfer and sync drain again after the picker has closed. Without KOReader
# credentials the sync only drains the plugin queues. Its page is still on the
# way to the panel then, and a toast that finds the panel busy is dropped. So
# alpha uses an address that never answers: beta is drained once the page rests.
RETRY = ('join-transfer', 'join-sync')
AGAIN = (*RETRY, 'sleep-transfer')  # Transfer drains again on its way to the sleep case too.
# Transfer restarts the guest to join with a clean heap. Its picker belongs to the second boot.
RESTARTS = ('join-transfer', 'sleep-transfer')
# failed: the server rejects the second request of alpha, so its line stays
# queued and beta is still served. refused: the popup cannot get its memory.
# retry: the drain in the picker delivers nothing, so the next one does.
VARIANTS = ('all', 'failed', 'refused', 'retry')
# Takes the memory of a popup above a copy of the screen. A popup inside a live list does not come here.
POPUP = 'xp_ffi::app::scene::overlay::begin'
# The X4 has no battery here. It reads 0%, and sleep does not join below 20%.
BATTERY = '_ZNK15HalPowerManager21readBatteryPercentageERt'
REFRESH = re.compile(r'\[EPD\] (displayBuffer mode=\d+|displayGrayBuffer|displayWindow.*)')
PLUGIN = re.compile(r'\[PEVT\] (.*)')
ACTIVITY = re.compile(r'((?:Entering|Exiting) activity: \w+)')
STAMP = re.compile(r'^\[(\d+)\]')


def plugins(root, port, silent):
    """alpha has two queued lines and beta one. Sleep adds one to each."""
    made = []
    for name, lines in (('alpha', 2), ('beta', 1)):
        folder = root / name
        folder.mkdir(parents=True)
        host = '10.0.2.9' if silent and name == 'alpha' else '10.0.2.2'
        handler = {'request': {'url': f'http://{host}:{port}/{name}/{{event.n}}'},
                   'toast': f'{name} delivered {{event.n}}'}
        capture.save(folder / 'manifest.json', dict(title=name, description='Toast fixture'))
        capture.save(folder / 'device.json', dict(events={'book.downloaded': handler,
                                                          'sleep.enter': dict(handler, toast=f'{name} sleeps')}))
        (folder / 'events.jsonl').write_text(''.join(
            json.dumps({'e': 'book.downloaded', 'id': f'fixture-{i}', 'ts': 1, 'vars': {'n': str(i)}},
                       separators=(',', ':')) + '\n' for i in range(1, lines + 1)))
        made.append((folder, '/.crosspoint/plugins'))
    return made


def refreshes(console):
    return len(REFRESH.findall(console.read_text(errors='replace')))


def serve(port, calls, variant, first, console):
    """Log each request with the refreshes requested before it.

    The guest stands still while it waits for the reply, so a short pause
    here lets its console output arrive without changing guest time.
    """
    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def do_POST(self):
            time.sleep(0.2)
            calls.append([self.path, refreshes(console)])
            failed = (variant == 'failed' and self.path == '/alpha/2' or
                      variant == 'retry' and len(calls) <= first)
            self.send_response_only(500 if failed else 200)
            self.send_header('Connection', 'close')
            self.send_header('Content-Length', '0')
            self.end_headers()

        def log_message(self, *args):
            pass

    server = HTTPServer(('127.0.0.1', port), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def events(console):
    """[guest ms, kind, text] in the order the firmware logged them."""
    out = []
    for row in capture.refresh_rows(console):
        line = row['line']
        stamp = STAMP.match(line)
        for kind, pattern in (('plugin', PLUGIN), ('refresh', REFRESH), ('activity', ACTIVITY)):
            if match := pattern.search(line):
                out.append([int(stamp[1]) if stamp else None, kind, match[1]])
        if 'Entering deep sleep' in line:
            out.append([int(stamp[1]) if stamp else None, 'sleep', 'Entering deep sleep'])
    return out


def find_group(suite, name):
    base, fixture, settings = GROUPS.get(name, (name, None, {}))
    group, = (g for g in suite['groups'] if g['id'] == base)
    if fixture:
        group = dict(group, id=name, fixture=fixture, settings=dict(group.get('settings', {}), **settings))
    return group


def symbol(elf, name):
    """The linker name of a Rust function. It holds a hash that differs between builds."""
    plain, readable = (subprocess.run([recovery.tool('nm'), *option, '--defined-only', str(elf)], check=True,
                                      capture_output=True, text=True).stdout.splitlines() for option in ([], ['-C']))
    found = [a.split()[2] for a, b in zip(plain, readable) if b.split(None, 2)[2] == name]
    if len(found) != 1:
        raise RuntimeError(f'{name}: found {len(found)} functions, expected one')
    return found[0]


def steps(group, count, trigger, variant, machine):
    screens = [s for s in group['screens'] if machine in s.get('machines', ['x3', 'x4'])][:count]
    if group['id'] in AFTER_PLUGINS:
        screens[0] = dict(screens[0], steps=['press:down', *screens[0]['steps']])
    if trigger == 'pick':
        # The debugger sets the signal levels while the scan runs.
        last = dict(screens[-1], steps=[*screens[-1]['steps'][:-1], 'mark:scan-started', screens[-1]['steps'][-1]])
        screens = [*screens[:-1], last]
    lines = capture.steps_for(dict(group, screens=screens), machine)
    if trigger.startswith('join'):
        # The picker joins by itself. Its picture depends on the moment.
        del lines[max(i for i, line in enumerate(lines) if line.startswith('press:')) + 1:]
    done = 'wait-log:\\[PEVT\\] beta: drained'
    if trigger == 'pick':
        lines += ['press:confirm', done]
    elif trigger.startswith('join'):
        lines += [done] * (2 if variant == 'retry' else 1)
    if trigger == 'join-sleep':
        lines.append('wait-log:Web server started')
    if trigger.endswith('sleep'):
        lines += ['wait-quiet:2', 'mark:trigger', 'press:power:1600', done, 'wait-log:Entering deep sleep']
    return lines + ['wait-quiet:3', 'shot:end', 'mark:end', 'heap:end']


def run(build, identity, out, machine, dark, name, variant, gdb, port):
    group_id, count, activity, trigger = CASES[name]
    # Requests of the drain that delivers nothing.
    first = 0 if variant != 'retry' else 1 if name == 'join-sync' else 2
    suite = json.loads((HERE / 'screens.json').read_text())
    group = find_group(suite, group_id)
    out.mkdir(parents=True, exist_ok=False)
    config = out / 'config'
    config.mkdir()
    settings = dict(suite['settings'], screenInverted=dark, pluginsEnabled=1)
    settings.update(group.get('settings', {}))
    capture.save(config / 'settings.json', settings)
    capture.save(config / 'state.json', {'showBootScreen': True})
    for filename, contents in group.get('config_files', {}).items():
        if name == 'join-sync' and filename == 'koreader.json':
            continue
        capture.save(config / filename, contents)
    if trigger != 'pick':
        capture.save(config / 'wifi.json', dict(lastConnectedSsid=AP, credentials=[dict(ssid=AP, password='')]))
    assets = fixtures.prepare(out, group.get('fixture', 'empty')) + plugins(out / 'plugins', port, first == 1)
    script = out / 'steps.txt'
    script.write_text('\n'.join(steps(group, count, trigger, variant, machine)) + '\n')
    cmd = [identity['cli'], 'run', str(build), '--machine', machine, '--qemu', str(Path(identity['qemu']).parent),
           '--sleep', 'off', '--rtc', '2026-01-01T09:00:00', '--input-quiet', '200', '--timeout', '90',
           '--ready-timeout', '60', '--out', str(out / 'run'), '--script', str(script), '--wifi',
           '--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on',
           '--qemu-arg=-trace', '--qemu-arg=uc8279_refresh', '--qemu-arg=-D', f'--qemu-arg={out / "panel.trace"}',
           '--qemu-arg=-plugin', f"--qemu-arg={identity['wire_plugin']},out={out / 'wire'}"]
    if group.get('boot'):
        cmd += ['--settle', '0', '--panel-idle', '0']
    for path in sorted(config.iterdir()):
        cmd += ['--put', f'{path}=/.crosspoint']
    for asset, target in assets:
        cmd += ['--put', f'{asset}={target}']
    env = dict(os.environ, X4NET=f'-nic user,model=esp32_wifi,restrict=on,guestfwd=tcp:10.0.2.2:{port}-guest-http')
    calls = []
    server = serve(port, calls, variant, first, out / 'run/console.jsonl')
    try:
        with (out / 'run.log').open('w') as log, (out / 'stderr.log').open('w') as err:
            wanted = 'wifi-scan' if trigger == 'pick' else group.get('fault')
            popup = [symbol(build / 'firmware.elf', POPUP)] if variant == 'refused' else []
            denied = popup + [BATTERY] * (machine == 'x4' and trigger.endswith('sleep'))
            if variant == 'refused' and name in RESTARTS:
                # The restart loads the program again, so refuse the popup only now. The
                # battery does not matter here: the guest has joined before it sleeps.
                code = fault.run_with_breakpoint(
                    cmd, build, out, log, err, gdb, None, env=env, denied=popup,
                    after=(out / 'run/console.jsonl', 'Entering activity: WifiSelection', 1))
            elif wanted or denied:
                code = fault.run_with_breakpoint(cmd, build, out, log, err, gdb, wanted, env=env, denied=denied)
            else:
                code = subprocess.run(cmd, stdout=log, stderr=err, env=env, timeout=240).returncode
    finally:
        server.shutdown()
        server.server_close()
    if code:
        raise RuntimeError(f'{machine} {name}: emulator exit {code}, see {out}')
    rows = capture.records(out / 'run/run.jsonl')
    trace = events(capture.records(out / 'run/console.jsonl'))
    frames, _, triggers = reference.wire(out / 'wire', 0x12 if machine == 'x3' else 0x20)
    panel = out / 'panel.trace'
    result = dict(
        case=name, variant=variant, machine=machine, dark=dark, calls=calls, events=trace,
        shots=[(r['name'], r['pixels_sha256']) for r in rows if r.get('step') == 'shot'],
        heap=[(r['name'], r['free'], r['min_free'], r['largest']) for r in rows if r.get('step') == 'heap'],
        triggers=triggers, transactions=len(frames),
        wire_sha256=hashlib.sha256('\n'.join(frames).encode()).hexdigest(),
        controller=[line[line.index('uc8279_refresh '):] for line in panel.read_text().splitlines()
                    if 'uc8279_refresh ' in line] if panel.exists() else [])
    capture.save(out / 'result.json', result)
    check(result, activity, trigger, first)
    return result


def expected_calls(trigger, variant, first, again=False):
    """The requests of all drains. again: the screen under the picker drains once more after the join."""
    if trigger == 'join-sleep':
        # A rejected line stays first in its queue and holds back the line of sleep.enter.
        alpha = '/alpha/2' if variant == 'failed' else '/alpha/{event.n}'
        return expected_calls('join', variant, first, again) + [alpha, '/beta/{event.n}']
    if variant == 'retry':
        return ['/beta/1'] * 2 if first == 1 else ['/alpha/1', '/beta/1', '/alpha/1', '/alpha/2', '/beta/1']
    if variant == 'failed':
        return (['/alpha/1', '/alpha/2', '/beta/1'] + ['/alpha/2'] * again +
                (['/beta/{event.n}'] if trigger == 'sleep' else []))
    calls = ['/alpha/1', '/alpha/2'] + (['/alpha/{event.n}'] if trigger == 'sleep' else []) + ['/beta/1']
    return calls  # Four lines per drain: sleep leaves the second line of beta.


def check(result, activity, trigger, first_calls):
    where = f"{result['machine']} {result['case']} {result['variant']}"
    calls = expected_calls(trigger, result['variant'], first_calls, result['case'] in AGAIN)
    if [path for path, _ in result['calls']] != calls:
        raise RuntimeError(f"{where}: requests {result['calls']}, expected {calls}")
    # The activity on top when the drain ends.
    drains = [i for i, (_, _, text) in enumerate(result['events']) if text.startswith('alpha: drained')]
    first = drains[-1 if trigger == 'join-sleep' else 0]
    stack = []
    for _, kind, text in result['events'][:first]:
        if kind == 'activity':
            action, activity_name = text.split(' activity: ')
            stack.append(activity_name) if action == 'Entering' else stack.remove(activity_name)
    if stack[-1] != activity:
        raise RuntimeError(f'{where}: the drain ran over {stack}, expected {activity}')
    # One refresh between a delivered request and the next request, and after
    # the last one before the drain ends.
    drained = [i for i, (_, kind, text) in enumerate(result['events']) if kind == 'plugin' and ': drained' in text][-1]
    counts = [count for _, count in result['calls']]
    counts.append(sum(kind == 'refresh' for _, kind, _ in result['events'][:drained]))
    # After the last request of the picker, and the last one before sleep, the screen changes.
    moved = {first_calls - 1}
    if trigger == 'join-sleep' or result['case'] in AGAIN and result['variant'] == 'failed':
        moved |= {2} | ({len(calls) - 3} if trigger == 'join-sleep' else set())
    for i, (path, before, after) in enumerate(zip(calls, counts, counts[1:])):
        variant = result['variant']
        failed = (variant == 'refused' or variant == 'failed' and path == '/alpha/2' or
                  i < first_calls)
        if i in moved:
            continue
        if after - before != (0 if failed else 1):
            raise RuntimeError(f'{where}: {after - before} refreshes after {path}')


def summary(result):
    """What the golden file keeps: the refreshes, the panel bytes and the last picture."""
    return dict(refreshes=[text for _, kind, text in result['events'] if kind == 'refresh'],
                triggers=result['triggers'], transactions=result['transactions'],
                wire_sha256=result['wire_sha256'], end=dict(result['shots'])['end'])


def check_golden(result, name, golden):
    if name in golden and golden[name] != summary(result):
        lines = [f'{key}: {summary(result)[key]}, expected {value}'
                 for key, value in golden[name].items() if summary(result)[key] != value]
        raise RuntimeError(f'{name} differs from {GOLDEN.name}: ' + '; '.join(lines))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--build', type=Path, required=True)
    p.add_argument('--emulator-identity', type=Path, required=True)
    p.add_argument('--out', type=Path, required=True)
    p.add_argument('--machines', nargs='+', choices=capture.MACHINES, default=capture.DEFAULT_MACHINES)
    p.add_argument('--dark', nargs='+', type=int, choices=[0, 1], default=[0, 1])
    p.add_argument('--cases', nargs='+', choices=list(CASES), default=list(CASES))
    p.add_argument('--variants', nargs='+', choices=VARIANTS, default=['all'])
    p.add_argument('--port', type=int, default=DEFAULT_PORT)
    p.add_argument('--slot', type=int, help='add the emulator slot number minus one to the port')
    p.add_argument('--gdb', type=Path,
                   default=Path.home() / '.platformio/packages/tool-riscv32-esp-elf-gdb/bin/riscv32-esp-elf-gdb')
    p.add_argument('--update-golden', action='store_true',
                   help='write the results of these cases to plugin_toast.golden.json')
    args = p.parse_args()
    golden = json.loads(GOLDEN.read_text())
    port = resolve_port(args.port, args.slot)
    identity = json.loads(args.emulator_identity.read_text())
    for key in ['cli', 'qemu', 'wire_plugin']:
        if capture.sha(identity[key]) != identity[key + '_sha256']:
            raise ValueError(f'{key} identity mismatch')
    for machine in args.machines:
        for dark in args.dark:
            for name in args.cases:
                for variant in args.variants:
                    if variant == 'retry' and name not in RETRY:
                        continue
                    key = f'{name}-{variant}-{machine}-{dark}'
                    result = run(args.build.resolve(), identity, args.out.resolve() / key,
                                 machine, dark, name, variant, args.gdb, port)
                    if args.update_golden:
                        golden[key] = summary(result)
                        capture.save(GOLDEN, golden)
                    check_golden(result, key, golden)
                    print('PASS', name, variant, machine, dark, flush=True)


if __name__ == '__main__':
    main()
