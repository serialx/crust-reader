"""Check exact probe output across exits, faults and signals on the Mac."""
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parents[1] / "rust/crates/crust-sim/native"


def check(command, status, expected, sent=None):
    with tempfile.TemporaryFile() as log:
        with subprocess.Popen(command, stdout=log, stderr=subprocess.PIPE) as process:
            try:
                if sent is not None:
                    if not select.select([process.stderr], [], [], 10)[0] or process.stderr.readline() != b"ready\n":
                        raise ValueError("probe did not reach signal checkpoint")
                    os.kill(process.pid, sent)
                _, error = process.communicate(timeout=10)
            finally:
                if process.poll() is None:
                    process.kill()
        log.seek(0)
        actual = log.read()
    if process.returncode != status or actual != expected:
        raise ValueError(f"{command}, signal {sent}: exit {process.returncode}, "
                         f"expected {status}, got {len(actual)} bytes ending {actual[-100:]!r}, "
                         f"expected {len(expected)} ending {expected[-100:]!r}, stderr {error[-200:]!r}")


def endings(root):
    # Use a single named page. Never dereference its address.
    (root / "data.inc").write_text("DATA(WiFi)\n")
    subprocess.run(["clang++", "-std=c++20", "-I", root, "-I", NATIVE, "-c",
                    HERE / "OutputTest.cpp", NATIVE / "output.cpp"], cwd=root, check=True)
    binary = root / "output"
    subprocess.run(["rustc", "-Cpanic=abort", HERE / "output_test.rs", "-Clink-arg=OutputTest.o",
                    "-Clink-arg=output.o", "-lc++", "-o", binary], cwd=root, check=True)
    trace = b"before\n" + b"".join(b"line %d\n" % i for i in range(10000)) + b"from Rust\n"
    for mode, status in [("return", 0), ("exit", 86), ("abort", -signal.SIGABRT), ("panic", -signal.SIGABRT)]:
        check([binary, mode], status, trace)
    check([binary, "stop"], 86, trace + b"stop WiFi\n")
    for sig in [signal.SIGTERM, signal.SIGABRT, signal.SIGBUS, signal.SIGSEGV]:
        status = 128 + sig if sig in (signal.SIGBUS, signal.SIGSEGV) else -sig
        check([binary, "signal"], status, trace, sig)


def main(probe):
    start = b"call xp_font_registry_init\n"
    teardown = b"call xp_native_shape_lock\n" * 2
    check([probe, "no-boot"], 1, start + teardown)
    check([probe, "boot", os.devnull, os.devnull, os.devnull], 1, start + b"continuous X3 boot\n" + teardown)
    check([probe, "settings-slot-test"], 86, start + b"call heap_caps_malloc\n" + teardown)
    check([probe, "keyboard-slot-test"], 86, start + b"call keyboard.lock\ncall keyboard.unlock\n"
          b"call keyboard.forget\ncall keyboard.release\nstop narrow keyboard history\n")
    with tempfile.TemporaryDirectory() as work:
        endings(Path(work))


if __name__ == "__main__":
    main(sys.argv[1])
