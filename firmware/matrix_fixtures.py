"""Restore the three reference strengths on the radio side of the UI oracle."""

import ast
import functools
import hashlib
import re
import subprocess
import tempfile
import time
from pathlib import Path


def symbol_image(build, dest):
    # Loading all DWARF can take longer than the virtual radio's scan.
    # These late attachments inspect registers and link symbols only.
    dest.mkdir()
    subprocess.run(
        [prefix + "strip", "--strip-debug", "-o", dest / "firmware.elf", build / "firmware.elf"], check=True
    )


def displayed_source(gdb, build, symbols):
    # Get the member offset from this image before the guest clock starts.
    layout = subprocess.check_output(
        [
            gdb,
            "-nx",
            "--batch",
            build / "firmware.elf",
            "-ex",
            'printf "source offset %u\\n", (unsigned)&((GfxRenderer*)0)->lastSource',
            "-ex",
            "info address ScreenshotUtil::withSource",
        ],
        text=True,
    )
    (offset,) = re.findall(r"source offset (\d+)", layout)
    (address,) = re.findall(r"is at (0x[0-9a-f]+)", layout)
    (symbols / "source").write_text(f"{address} {offset}")


def scan(fault, symbols, hub=False):
    original = fault.run_with_breakpoint

    def enter(cmd, build, case, stdout, stderr, gdb, reason, **options):
        if reason in ("sleep-compact", "sleep-copy-refused", "wifi-scan") and not options.get("grid"):
            build = symbols
        if reason == "displayed-source":
            build = symbols
            address, offset = (symbols / "source").read_text().split()
            options["source_layout"] = (int(address, 16), int(offset))
        if options.get("after"):
            stream, text, count = options["after"]
            options["after"] = stream, text.replace("heap:", "mark:heap-"), count
        return original(cmd, build, case, stdout, stderr, gdb, reason, **options)

    fault.run_with_breakpoint = enter
    mapping = next(
        line.split("=", 1)[1] for line in fault.WIFI_SCAN.splitlines() if line.startswith("signals =")
    )
    signals = {
        hashlib.sha256(name.encode()).hexdigest(): strength + 96
        for name, strength in ast.literal_eval(mapping).items()
    }
    fault.WIFI_SCAN = (
        """hbreak *board_scan_sample
set $scan_bp = $bpnum
python
import hashlib
strengths = """
        + repr(signals)
        + """
inferior = gdb.selected_inferior()
while strengths:
    gdb.execute('continue',to_string=True)
    if int(gdb.parse_and_eval('$_hit_bpnum'))!=int(gdb.parse_and_eval('$scan_bp')):
        raise gdb.GdbError('scan hook not reached')
    arg = lambda n:int(gdb.parse_and_eval('$a'+str(n)))
    name = bytes(inferior.read_memory(arg(0),arg(1)))
    value = strengths.pop(hashlib.sha256(name).hexdigest())
    inferior.write_memory(arg(2),bytes([value&255]))
print('Validated all virtual radio rows')
end
detach
quit"""
    )
    if hub:
        from elftools.elf.elffile import ELFFile

        old = b"https://pluginhub.crosspointreader.com/"
        new = b"http://10.0.2.2:18736/hhhhhhhhhhhhhhhh/"
        with (symbols / "firmware.elf").open("rb") as stream:
            (addr,) = [
                s["p_vaddr"] + m.start()
                for s in ELFFile(stream).iter_segments()
                if s["p_type"] == "PT_LOAD"
                for m in re.finditer(re.escape(old), s.data())
            ]
        assert len(old) == len(new)
        fault.WIFI_SCAN = (
            f"""python
guest=gdb.selected_inferior()
assert bytes(guest.read_memory({addr},{len(old)}))=={old!r}
guest.write_memory({addr},{new!r})
end
"""
            + fault.WIFI_SCAN
        )


prefix = str(Path.home() / "pio-slots/slot-hybrid/packages/toolchain-riscv32-esp/bin/riscv32-esp-elf-")


@functools.cache
def symbols(elf):
    return subprocess.check_output([prefix + "nm", "-nC", elf], text=True)


def sym(elf, name):
    (addr,) = re.findall(r"^([a-f0-9]+) [Tt] " + re.escape(name) + r"$", symbols(elf), re.M)
    return "0x" + addr


def stop(elf, name, cond=""):
    return f"thbreak *{sym(elf, name)}{cond}\ncontinue\n"


def go(cmd, build, out, fo, fe, name, gdb):
    elf = build / "firmware.elf"
    park = name.startswith("park/")
    if "vcom" in name:
        code = subprocess.check_output(
            [prefix + "objdump", "-Cd", "--disassemble=xp_native_sleep_vcom", elf], text=True
        )
        (pc,) = re.findall(r"([a-f0-9]{8}):[^\n]*beqz.*a0,", code)
        steps = "thbreak *0x" + pc + "\ncontinue\nset $a0=1\n" + stop(elf, "Panel::refreshVcom()")
    elif name.endswith(("-sl3-oom", "-sl3-sd")):
        steps = stop(elf, "board_sleep", " if $a2 == 3")
        if name.endswith("sd"):
            steps += (
                stop(elf, "HalStorage::openFileForRead(char const*, char const*, HalFile&)") + "x/s $a2\n"
            )
        else:
            steps += (
                stop(elf, "crust_application::png::overlay::draw")
                + stop(elf, "heap_caps_malloc", " if $a0 > 8192")
                + "p/d $a0\n"
            )
        steps += "set $a0=0\nset $pc=$ra\n"
    elif name.startswith("custom/") and ("message" in name or "crash" in name):
        steps = stop(elf, "guest_launch") + "set $a1=1\n"
        if "message" in name:
            # Route the startup crash branch through its sibling message arm. Continue at the normal boot input handoff.
            code = subprocess.check_output(
                [prefix + "objdump", "-Cd", "--disassemble=guest_launch", elf], text=True
            )
            message = re.search(r"\bbnez\s+a0,[^\n]+\n([0-9a-f]+):[^\n]*lui\s+a1", code)[1]
            done = re.search(
                r"goToFullScreenMessage[^\n]+\n.*?\b_M_dispose\(\)>\n\s*([0-9a-f]+)", code, re.S
            )[1]
            at, after = re.search(
                r"([0-9a-f]+):[^\n]+jal\s+[^\n]*goToCrashReport\(\)>\n([0-9a-f]+)", code
            ).groups()
            steps += f"thbreak *0x{at}\ncontinue\nset $pc=0x{message}\nthbreak *0x{done}\ncontinue\nset $pc=0x{after}\n"
    elif park:
        code = subprocess.check_output([prefix + "objdump", "-d", "--no-show-raw-insn", elf], text=True)
        (site,) = re.findall(r"li\s+a0,276\n\s*([0-9a-f]+):\s+jal\s+[0-9a-f]+ <heap_caps_malloc>", code)
        steps = f"""hbreak *0x{site}
set $hits=0
commands
silent
if $a0 != 276
 quit 1
end
set $hits=$hits+1
set $a0=0
set $pc=0x{int(site, 16) + 4:x}
continue
end
hbreak *{sym(elf, "xp_native_restore_navigation")}
continue
if $hits != 2
 quit 1
end
thbreak *$ra
continue
if $a0 != 1
 quit 1
end
set {{unsigned short}}$pc = 0xa001
if * (unsigned short*) $pc != 0xa001
 quit 1
end
"""
        cmd.extend(["--hold", "--hold-timeout", "75", "--settle", "0", "--panel-idle", "0"])
        (out / "steps").write_text("mark:begin\n")
    else:
        return subprocess.run(cmd, stdout=fo, stderr=fe, timeout=105).returncode
    with tempfile.TemporaryDirectory(prefix="eink-qemu-pwr-", dir="/tmp") as td:
        sock = Path(td) / "qemu.sock"
        cmd += ["--qemu-arg=-gdb", f"--qemu-arg=unix:{sock},server=on,wait=off", "--qemu-arg=-S"]
        script = out / "fault.gdb"
        script.write_text(
            f"set pagination off\nset confirm off\nset remotetimeout 30\nfile {elf}\ntarget remote {sock}\nset language c\n"
            + steps
            + "echo confirmed\\n\ndetach\nquit\n"
        )

        def session(op, *extra):
            return subprocess.run(
                [cmd[0], op, "--session", out / "run", *extra], stdout=fo, stderr=fe, timeout=30, check=True
            )

        proc = subprocess.Popen(cmd, stdout=fo, stderr=fe)
        try:
            for i in range(500):
                if sock.exists():
                    break
                time.sleep(0.025)
            assert sock.exists()
            with (out / "gdb.log").open("w") as log:
                subprocess.run([gdb, "--batch", "-x", script], stdout=log, stderr=log, timeout=62, check=True)
            proof = (out / "gdb.log").read_text()
            assert "confirmed" in proof and "SIGINT" not in proof
            if name.endswith("sl3-sd"):
                assert '"/sleep.bmp"' in proof
            if park:
                session("do", "shot:park")
                stopproc = subprocess.Popen([cmd[0], "stop", "--session", out / "run"], stdout=fo, stderr=fe)
                try:
                    return proc.wait(timeout=25)
                finally:
                    if stopproc.poll() is None:
                        stopproc.terminate()
                    stopproc.wait(timeout=10)
            return proc.wait(timeout=85)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=15)
