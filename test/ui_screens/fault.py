"""Emulator-only boot breakpoints; never connects to hardware."""
import mmap
import subprocess
import tempfile
import time
from pathlib import Path


def run_with_breakpoint(cmd, build, case, stdout, stderr, gdb, fault):
    with tempfile.TemporaryDirectory(prefix='ui-oracle-gdb-') as temporary:
        socket = Path(temporary) / 'qemu.sock'
        cmd += ['--qemu-arg=-gdb', '--qemu-arg=unix:' + str(socket) + ',server=on,wait=off', '--qemu-arg=-S']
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
        script.write_text(f'''set pagination off
set confirm off
set remotetimeout 30
file {build / 'firmware.elf'}
target remote {socket}
{commands}
''')
        with subprocess.Popen(cmd, stdout=stdout, stderr=stderr) as process:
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
