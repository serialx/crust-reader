"""Emulator-only fixture breakpoints; never connects to hardware."""
import json
import mmap
import subprocess
import tempfile
import time
from pathlib import Path


# eink-qemu 0.10.0 adds rand() % 10 to every frame's RSSI. Restore the
# virtual APs' nominal values at the first scan read, before the application
# sees any rows. Keep the driver order so the firmware must still sort them.
WIFI_SCAN = '''hbreak WiFiScanClass::_getScanInfoByIndex
set $scan_bp = $bpnum
continue
if $_hit_bpnum != $scan_bp
    quit 1
end
set $aps = (wifi_ap_record_t *) WiFiScanClass::_scanResult
python
signals = {"PICSimLabWifi": -25, "Espressif": -30, "MasseyWifi": -40}
count = int(gdb.parse_and_eval("WiFiScanClass::_scanCount"))
if count != len(signals):
    raise gdb.GdbError(f"Expected three virtual APs, found {count}")
for i in range(count):
    ap = gdb.parse_and_eval(f"$aps[{i}]")
    name = ap["ssid"].string()
    if name not in signals:
        raise gdb.GdbError(f"Unexpected or duplicate virtual AP: {name}")
    # esp32s3_wifi.c:218 also biases each reading by 96. Keep that offset.
    signal = signals.pop(name) + 96
    print(f"AP {i} {name} RSSI {int(ap['rssi'])} -> {signal}")
    gdb.execute(f"set variable $aps[{i}].rssi = {signal}")
end
detach
quit'''


def return_false(functions):
    """GDB commands that make these guest functions return false: li a0,0 and ret (RVC)."""
    return ''.join(f'''set $code = (unsigned short *)&{name}
set $code[0] = 0x4501
set $code[1] = 0x8082
if $code[0] != 0x4501 || $code[1] != 0x8082
    quit 1
end
echo Denied {name}\\n
''' for name in functions)


BOOT_HIT = 'Confirmed Boot exit'


def boot_commands(target, hold_breakpoint):
    # A heap walk sends QMP cont. On X4 the breakpoint must still be there
    # when that happens, so execution stops again before the first exit instruction.
    wait = """python
import os
if os.read(0, 1) != b'1':
    raise gdb.GdbError("Boot heap command was not acknowledged")
end
""" if hold_breakpoint else ''
    return f"""set breakpoint always-inserted {'on' if hold_breakpoint else 'off'}
hbreak {target}
commands
silent
python print("{BOOT_HIT}", flush=True)
{wait}disconnect
quit
end
continue
quit 1"""


def wait_for_boot(case, process, debugger, log, held):
    """Require the breakpoint and the final picture mark, in either order."""
    run = case / 'run'
    deadline = time.monotonic() + 60
    while True:
        status = debugger.poll()
        hit = BOOT_HIT in Path(log.name).read_text().splitlines()
        if status is not None and (status or not hit or held):
            raise RuntimeError(f'{case}: Boot exit not confirmed or GDB failed ({status}), see {log.name}')
        if hit and (held or status == 0) and (run / 'session.json').exists():
            break
        if time.monotonic() >= deadline or process.poll() is not None:
            missing = 'session'
            if not hit:
                missing = 'exit breakpoint'
            elif not held and status is None:
                missing = 'GDB exit'
            raise RuntimeError(f'{case}: Boot {missing} not confirmed')
        # Watch for early CLI death while polling the two independent producers.
        try:
            process.wait(timeout=0.01)
        except subprocess.TimeoutExpired:
            pass
    rows = (run / 'run.jsonl').read_text().splitlines()
    last = json.loads(rows[-1]) if rows else {}
    if last.get('text') != 'mark:after-boot' or not last.get('ok'):
        raise RuntimeError(f'{case}: missing final Boot mark')


def boot_script(cmd, case):
    """Keep the full contract in steps.txt. Send only its prefix at startup."""
    index = cmd.index('--script') + 1
    steps = Path(cmd[index]).read_text().splitlines()
    if (len(steps) != 7 or steps[-1] != 'heap:boot' or
            any(step.startswith('heap:') for step in steps[:-1])):
        raise ValueError(f'{case}: expected seven Boot steps ending in a single heap:boot')
    prefix = case / 'boot-prefix.txt'
    prefix.write_text('\n'.join(steps[:-1]) + '\n')
    cmd[index] = str(prefix)
    return steps


def check_boot_steps(run, expected):
    rows = (json.loads(line) for line in (run / 'run.jsonl').read_text().splitlines())
    steps = [row for row in rows if row.get('type') == 'step']
    if ([row.get('text') for row in steps] != expected or
            any(row.get('ok') is not True for row in steps)):
        raise RuntimeError(f'{run}: missing, failed or out-of-order Boot step')


def boot_session(cmd, case, process, debug, log, steps, x4, *, esp_hal=False):
    run = case / 'run'
    held = bool(steps) and x4
    with subprocess.Popen(debug, stdin=subprocess.PIPE, stdout=log, stderr=log) as debugger:
        try:
            wait_for_boot(case, process, debugger, log, held)
            if steps:
                check_boot_steps(run, steps[:-1])
                subprocess.run([cmd[0], 'do', '--session', run, steps[-1]], timeout=10, check=True,
                               stdout=subprocess.DEVNULL)
            if held:
                debugger.stdin.write(b'1')
                debugger.stdin.flush()
                if debugger.wait(timeout=10):
                    raise RuntimeError(f'{case}: Boot debugger failed, see {log.name}')
        except BaseException:
            if debugger.poll() is None:
                debugger.kill()
            raise

    if esp_hal and not x4:
        # The product's heap inspection resumes the CPU here, and its
        # controller stops the X3 on the first Home transfer. An esp-hal
        # image has no IDF heap to inspect. Resume it explicitly.
        def control(step):
            subprocess.run([cmd[0], 'do', '--session', run, step], timeout=10, check=True,
                           stdout=subprocess.DEVNULL)
        before = json.loads((run / 'run.jsonl').read_bytes().splitlines()[-1])['panel_refreshes']
        control('hmp:cont')
        until = time.monotonic() + 60
        while (case / 'panel.trace').read_text().count('uc8279_refresh ') <= before:
            if process.poll() is not None or time.monotonic() >= until:
                raise RuntimeError(f'{case}: missing first Home transfer')
            time.sleep(0.001)
        control('hmp:stop')
    if steps and not x4:
        # receipts.finish_boot owns the X3 session through the first Home refresh.
        code = process.wait(timeout=120)
    else:
        # "stop" waits for the run process to be reaped.
        with subprocess.Popen([cmd[0], 'stop', '--session', run], stdout=subprocess.DEVNULL) as stop:
            try:
                code = process.wait(timeout=10)
                if stop.wait(timeout=10):
                    raise RuntimeError(f'{case}: Boot session stop failed')
            except BaseException:
                if stop.poll() is None:
                    stop.kill()
                raise
    if code:
        raise RuntimeError(f'{case}: Boot session failed ({code})')
    if steps:
        # X3's controller also stops the CPU after the first Home transfer.
        check_boot_steps(run, steps if x4 else steps + ['hmp:stop'])
    if (x4 or (not steps and not esp_hal)) and 'Exiting activity: Boot' in (run / 'console.jsonl').read_text():
        raise RuntimeError(f'{case}: guest ran past Boot exit')
    return code


def run_with_breakpoint(cmd, build, case, stdout, stderr, gdb, fault, *,
                        env=None, grid=False, denied=(), after=None, endpoint=None, boot_heap=False, esp_hal=False,
                        source_layout=None):
    """denied names C functions or mangled symbols that return false from this breakpoint on.

    A restart of the guest reads the program from flash again and drops them. after=(file, text, count)
    denies them only once the running guest has written the text to that file count times.
    """
    with tempfile.TemporaryDirectory(prefix='ui-oracle-gdb-') as temporary:
        socket = Path(temporary) / 'qemu.sock'
        cmd += ['--qemu-arg=-gdb', '--qemu-arg=unix:' + str(socket) + ',server=on,wait=off']
        before_attach = ''
        if fault == 'boot-exit':
            script = case / 'boot-exit.gdb'
            # Paired captures also cover the pre-migration C++ owner.
            with (build / 'firmware.elf').open('rb') as elf, mmap.mmap(elf.fileno(), 0, access=mmap.ACCESS_READ) as image:
                rust_boot = image.find(b'logStartupActivity\0') >= 0
            target = '*logStartupActivity if $a1 == 0' if rust_boot else 'Activity::onExit()'
            x4 = cmd[cmd.index('--machine') + 1] == 'x4'
            steps = boot_script(cmd, case) if boot_heap else None
            cmd.extend(['--hold', '--hold-timeout', '100'])
            commands = boot_commands(target, boot_heap and x4)
        elif fault == 'sd-error':
            # Stop before the first loop handles held Power.
            script = case / 'sd-error.gdb'
            first_frame = '*guest_frame' if esp_hal else 'src/main.cpp:loop()'
            commands = f'''hbreak {first_frame}
commands
silent
disconnect
quit
end
continue'''
        elif fault in ('opds-details', 'plugin-details', 'opds-control', 'plugin-control'):
            # Case 13 supplies a real plugin row to the shipping activation
            # code. Fail one native surface construction, after the Rust
            # label and command buffers are owned, before the page is queued.
            script = case / (fault + '.gdb')
            launch = 'xp_' + fault.split('-')[0] + '_oracle_launch'
            commands = f'''hbreak *{launch}
continue
set language c
if $pc != (unsigned int)&{launch}
    quit 1
end
'''
            if fault.startswith('plugin-'):
                commands += 'set $a0 = 13\n'
            # Return null in the guest only (RVC li a0,0 and ret). Detach
            # before the CLI starts pausing the guest for button presses.
            if fault.endswith('-details'):
                commands += '''set $surface = (unsigned short *)&xp_native_details_surface
set $surface[0] = 0x4501
set $surface[1] = 0x8082
if $surface[0] != 0x4501 || $surface[1] != 0x8082
    quit 1
end
echo Denied Details surface
'''
            commands += 'detach\nquit'
        elif fault in ('sleep-copy-refused', 'sleep-compact'):
            # Attach after the last scripted mark. Auto-sleep needs no more buttons.
            after = True
            script = case / (fault + '.gdb')
            before_attach = f'''python
import time
deadline = time.monotonic() + 30
with open({str(stdout.name)!r}, 'rb') as events:
    while b'mark:before-{fault}' not in events.read():
        if time.monotonic() > deadline:
            raise gdb.GdbError('Missing {fault} entry mark')
        time.sleep(0.005)
        events.seek(0)
end
'''
            # Limit the 32 KiB refusals to sleep PNG processing. Let the guest
            # retry with smaller slices and report the final reason itself.
            commands = '''set language c
hbreak *xp_native_sleep_png
continue
delete breakpoints
'''
            if fault == 'sleep-compact':
                # Only the first window. The full-size page can lend blocks
                # to the decoder for the second attempt (sleep_art/frame.rs).
                commands += '''hbreak *heap_caps_malloc if $a0 == 32768
continue
set $a0 = 0
set $pc = $ra
detach
quit'''
            else:
                commands += '''hbreak *xp_native_sleep_left_out
set $reported = $bpnum
hbreak *heap_caps_malloc if $a0 == 32768
set $denied = 0
commands
silent
set $denied = $denied + 1
set $a0 = 0
set $pc = $ra
continue
end
continue
printf "Denied %d PNG windows\\n", $denied
if $_hit_bpnum != $reported || $a1 != 2 || $denied < 2
    quit 1
end
detach
quit'''
        elif fault == 'wifi-scan':
            # Override the CLI's AP switch only. Keep its isolated hub, without NAT.
            cmd += ['--qemu-arg=-global', '--qemu-arg=esp32_wifi.access-points=on']
            script = case / 'wifi-scan.gdb'
            # The CLI stops the guest to time each press. Attach only once
            # the last navigation press is over, while the scan is running.
            before_attach = f'''python
import time
with open({str(stdout.name)!r}, 'rb') as events:
    while b'mark:scan-started' not in events.read():
        time.sleep(0.005)
        events.seek(0)
end
'''
            commands = WIFI_SCAN
        elif fault == 'popup-label':
            # Refuse the first popup, a label, once. The bar that follows it has no label below.
            script = case / 'popup-label.gdb'
            commands = '''hbreak *xp_popup_submit
continue
set language c
if $pc != (unsigned int)&xp_popup_submit || *(unsigned int *)$a0 == 0
    quit 1
end
set $a0 = 0
set $pc = $ra
detach
quit'''
        elif fault == 'charge-after-wake':
            # The cold-boot decision alone sees the cable disconnected. Keep
            # the positive gauge current for all subsequent drawing samples.
            # xp_hal_wake_reason(deep, button, undefined, power, unknown, usb, cold_button)
            script = case / 'charge-after-wake.gdb'
            commands = """hbreak *xp_hal_wake_reason
continue
if $_hit_bpnum != 1 || $a5 != 1
    quit 1
end
set $a5 = 0
delete breakpoints
detach
quit"""
            if esp_hal:
                # LTO inlines the seven-argument HAL function. Stop at the
                # caller whose sole argument is the same boot cable sample.
                commands = commands.replace('*xp_hal_wake_reason', "*'crust_board::device::power::reason'")
                commands = commands.replace('$a5', '$a0')
        elif fault == 'loopback':
            script = case / 'loopback.gdb'
            addr, old, new = endpoint
            first_frame = '*guest_frame' if esp_hal else 'src/main.cpp:loop()'
            commands = f"""hbreak {first_frame}
continue
python
guest = gdb.selected_inferior()
if bytes(guest.read_memory({addr}, {len(old)})) != {old!r}:
    raise gdb.GdbError("Unexpected endpoint")
guest.write_memory({addr}, {new!r})
if bytes(guest.read_memory({addr}, {len(new)})) != {new!r}:
    raise gdb.GdbError("Failed to redirect endpoint")
end
detach
quit"""
        elif fault == 'panic-reset':
            script = case / 'reset-cause.gdb'
            # The panic decision precedes settings load. With grid injection
            # leave the guest stopped after returning, then run to reload.
            finish = '' if grid else 'detach\nquit'
            # Arduino checks the cause once before the routing decision.
            # The board's query runs once after binding the resources.
            target = '*crust_boot_crash' if esp_hal else 'HalSystem::isRebootFromPanic()\nignore 1 1'
            commands = f'''hbreak {target}
commands
silent
set $a0 = 1
set $pc = $ra
disable 1
{finish}
end
continue'''
        elif after and (fault == 'displayed-source' or (fault is None and denied)):
            # The CLI pauses the guest for navigation. Attach after its last press.
            script = case / (fault or 'denied')
            script = script.with_suffix('.gdb')
            path, text, count = after
            before_attach = f'''python
import os, time
deadline = time.monotonic() + 100
while not os.path.exists({str(path)!r}) or open({str(path)!r}, errors='replace').read().count({text!r}) < {count}:
    if time.monotonic() > deadline:
        raise gdb.GdbError('The guest did not reach the requested step')
    time.sleep(0.005)
end
'''
            commands = 'detach\nquit'
            if fault == 'displayed-source':
                # Under the capture lock, read only the pointer in the renderer.
                commands = r"""hbreak ScreenshotUtil::withSource
set $capture_bp = $bpnum
continue
if $_hit_bpnum != $capture_bp
    quit 1
end
printf "displayed-source=%d\n", renderer.lastSource != 0
detach
quit"""
                if source_layout is not None:
                    address, offset = source_layout
                    commands = commands.replace("ScreenshotUtil::withSource", f"*{address:#x}").replace(
                        "renderer.lastSource", f"*(unsigned int*)($a0+{offset})")
        elif fault is None and denied:
            script = case / 'denied.gdb'
            commands = 'hbreak *xp_app_loop\ncontinue\ndetach\nquit'
        elif fault is None and grid:
            script = case / 'grid.gdb'
            commands = 'detach'
        else:
            raise ValueError(f'Unknown emulator breakpoint: {fault}')
        if denied:
            commands = ('set language c\n' + return_false(denied) + 'detach').join(commands.rsplit('detach', 1))
        if grid:
            # A C3 discards a saved 4 during load. Restore it only in guest RAM,
            # just before boot reload, so setTheme itself must handle fallback.
            inject = """hbreak *_ZN7UITheme6reloadEv
set $reload_bp = $bpnum
continue
if $_hit_bpnum != $reload_bp
    quit 1
end
set variable ((CrossPointSettings*)&_ZZN16PersistableStoreI18CrossPointSettingsE11getInstanceEvE8instance)->uiTheme = 4
delete breakpoints
"""
            if before_attach:
                # Reattach for the scan only after the CLI has timed its presses.
                before_attach = f'target remote {socket}\n' + inject + 'detach\n' + before_attach
            elif fault == 'charge-after-wake':
                commands = commands.replace('detach', inject + 'detach')
            elif fault == 'panic-reset':
                commands += '\n' + inject + 'detach'
            else:
                commands = inject + commands
        if grid or fault != 'wifi-scan' and not after:
            cmd.append('--qemu-arg=-S')
        script.write_text(f'''set pagination off
set confirm off
set remotetimeout 30
file {build / 'firmware.elf'}
{before_attach}target remote {socket}
{commands}
''')
        with subprocess.Popen(cmd, stdout=stdout, stderr=stderr, env=env) as process:
            try:
                deadline = time.monotonic() + 30
                while not socket.exists():
                    if process.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError('Emulator GDB socket did not become ready')
                    time.sleep(0.05)
                with (case / 'gdb.log').open('w') as log:
                    debug = [str(gdb), '--batch', '-x', str(script)]
                    if fault == 'boot-exit':
                        try:
                            return boot_session(cmd, case, process, debug, log, steps, x4, esp_hal=esp_hal)
                        except (OSError, subprocess.SubprocessError, ValueError) as error:
                            raise RuntimeError(f'{case}: Boot exit session or GDB failed: {error}') from error
                    subprocess.run(debug, stdout=log, stderr=log, timeout=120 if after else 60, check=True)
                return process.wait(timeout=120)
            except BaseException:
                process.terminate()
                process.wait(timeout=20)
                raise
