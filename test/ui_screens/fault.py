"""Emulator-only fixture breakpoints; never connects to hardware."""
import mmap
import subprocess
import tempfile
import time
from pathlib import Path


# eink-qemu 0.10.0 adds rand() % 10 to every frame's RSSI. Restore the
# virtual APs' nominal values at the first scan read, before the application
# sees any rows. Keep the driver order so the firmware must still sort them.
WIFI_SCAN = '''hbreak WiFiScanClass::_getScanInfoByIndex
continue
if $_hit_bpnum != 1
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


def run_with_breakpoint(cmd, build, case, stdout, stderr, gdb, fault, *, env=None):
    with tempfile.TemporaryDirectory(prefix='ui-oracle-gdb-') as temporary:
        socket = Path(temporary) / 'qemu.sock'
        cmd += ['--qemu-arg=-gdb', '--qemu-arg=unix:' + str(socket) + ',server=on,wait=off']
        before_attach = ''
        if fault in ('boot-exit', 'sd-error'):
            # Stop before Home replaces Boot or the first loop handles held Power.
            target = 'src/main.cpp:loop()'
            if fault == 'boot-exit':
                # Paired captures also cover the pre-migration C++ owner.
                with (build / 'firmware.elf').open('rb') as elf, mmap.mmap(elf.fileno(), 0, access=mmap.ACCESS_READ) as image:
                    rust_boot = image.find(b'logStartupActivity\0') >= 0
                target = '*logStartupActivity if $a1 == 0' if rust_boot else 'Activity::onExit()'
            script = case / (fault + '.gdb')
            commands = f'''hbreak {target}
commands
silent
disconnect
quit
end
continue'''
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
        elif fault == 'panic-reset':
            script = case / 'reset-cause.gdb'
            commands = '''hbreak HalSystem::isRebootFromPanic()
ignore 1 1
commands
silent
set $a0 = 1
set $pc = $ra
disable 1
detach
quit
end
continue'''
        else:
            raise ValueError(f'Unknown emulator breakpoint: {fault}')
        if fault != 'wifi-scan':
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
                    subprocess.run([str(gdb), '--batch', '-x', str(script)], stdout=log, stderr=log, timeout=60, check=True)
                return process.wait(timeout=120)
            except BaseException:
                process.terminate()
                process.wait(timeout=20)
                raise
