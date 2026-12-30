"""Resolve chip clock callers and reduce a raw trace to the Power-held interval."""
from functools import lru_cache
import json
from pathlib import Path
import re
import subprocess


def one(label, matches):
    if len(matches) != 1:
        raise ValueError(f"expected one {label}, found {len(matches)}")
    return matches[0]


def screenshot_return(body, geometry, now):
    # Follow both function pointers loaded from the same Runtime. The first
    # instruction after the second indirect call still has the result in a0.
    pair = (rf"lw\s+(\w+),{geometry}\((\w+)\)\n[0-9a-f]+:\s+\w+\s+lw\s+(\w+),{now}\(\2\)\n"
            r"[0-9a-f]+:\s+\w+\s+addi\s+a0,sp,\d+\n[0-9a-f]+:\s+\w+\s+jalr\s+\1\n"
            r"[0-9a-f]+:\s+\w+\s+lbu\s+\w+,\d+\(sp\)\n[0-9a-f]+:\s+\w+\s+jalr\s+\3\n"
            r"([0-9a-f]+):\s+\w+\s+addi\s+\w+,sp,\d+\n[0-9a-f]+:\s+\w+\s+sw\s+a0,")
    return one("screenshot clock site", list(re.finditer(pair, body)))[4]


def resolve(elf, assembly):
    from elftools.elf.elffile import ELFFile

    abi = Path(__file__).parents[1] / "xp-ffi/src/app/abi.rs"
    runtime = abi.read_text().split("pub struct Runtime {")[-1].partition("    pub delay_ms:")[0]
    shipping = re.sub(r'    #\[cfg\(feature = "app-test"\)\]\n    pub .+\n', '', runtime)
    fields = re.findall(r'    pub (\w+): unsafe extern "C" fn', shipping)
    if fields[-3:] != ["display_geometry", "header_back_clear", "now_ms"]:
        raise ValueError("unexpected Runtime clock layout")
    geometry, now = [4 * fields.index(key) for key in ("display_geometry", "now_ms")]
    symbols = subprocess.check_output(["riscv32-esp-elf-nm", "-C", elf], text=True)
    table = one("runtime table", re.findall(
        r"^([a-f0-9]+) r \(anonymous namespace\)::appRuntime\(\)::runtime$", symbols, re.M))
    with elf.open("rb") as stream:
        image = ELFFile(stream)
        if image.elfclass != 32 or not image.little_endian:
            raise ValueError("expected a little-endian X3 image")
        stream.seek(one("clock pointer", list(image.address_offsets(int(table, 16) + now))))
        target = int.from_bytes(stream.read(4), "little")

    blocks = assembly.split("\n\n")

    def body(symbol):
        return one(symbol, [b for b in blocks if b.partition("\n")[0].endswith(symbol + ">:")])

    wrapper = one("clock target", [b for b in blocks if b.startswith(f"{target:x} <")])
    if not re.search(r"\bj\s+[a-f0-9]+ <millis>", wrapper):
        raise ValueError("unexpected runtime clock target")
    ret = one("millis return", re.findall(r"^(\w+):\s+\w+\s+ret$", body("<millis"), re.M))
    shot = screenshot_return(body("<xp_ffi::app::take_screenshot"), geometry, now)
    manual = one("manual turn clock", re.findall(
        rf"lw\s+a0,{now}\(a0\)\n\w+:\s+\w+\s+jalr\s+a0\n(\w+):", body("::manual_turn_input")))
    print(f"runtime clock {target:#x}, millis return {ret}, screenshot return {shot}, manual {manual}", flush=True)
    return f"#define NOW {target:#x}\n#define RET 0x{ret}\n#define SAMPLE 0x{shot}\n", {shot: "shot", manual: "manual"}


def contacts(steps):
    keys = [s for s in steps if s.get("text", "").startswith("hmp:qom-set /machine/x3-keys ")]
    if [s["text"].split()[-2:] for s in keys] != [
            ["power", "true"], ["down", "true"], ["down", "false"], ["power", "false"]]:
        raise ValueError("expected Power and Down presses followed by Down and Power releases")
    start = steps[0]["guest_ms"]
    origin = steps[0].get("fw_ms", start)
    ticks = [s["guest_ms"] - start + origin for s in keys]
    if ticks != sorted(ticks) or ticks[1] == ticks[2]:
        raise ValueError("invalid screenshot chord interval")
    # Apply both edges in order at a shared tick, keeping the final mask.
    return dict(zip(ticks, (64, 96, 64, 0)))


def window(lines, tags, power):
    """Pair the runtime entry with its own millis return. Direct millis calls are unrelated."""
    pending = None
    samples = []
    previous = 0
    for i, line in enumerate(lines):
        kind, caller, raw = line.split()
        value = int(raw)
        if kind == "N" and pending is None:
            pending = caller
        elif kind == "R":
            if value < previous:
                raise ValueError("backward millis sample")
            previous = value
            if caller == pending:
                pending = None
                if value >= power:
                    if caller not in tags:
                        raise ValueError(f"unknown runtime caller {caller}")
                    samples.append((tags[caller], value))
        elif kind == "S":
            if (pending or not samples or tags.get(caller) != "shot" or samples[-1] != ("shot", value)
                    or lines[i - 1].split() != ["R", caller, raw]):
                raise ValueError("independent screenshot sample differs")
            if any(tag == "shot" for tag, _ in samples[:-1]):
                raise ValueError("ambiguous screenshot clock")
            return samples
        else:
            raise ValueError("ambiguous clock trace")
    raise ValueError("missing independent screenshot sample")


def save(case, tags, output):
    steps = [s for s in map(json.loads, (case / "run/run.jsonl").read_text().splitlines()) if s.get("type") == "step"]
    trace = (case / "run.coverage.clock").read_text().splitlines()
    if sum(line.startswith("S ") for line in trace) != 1:
        raise ValueError("expected exactly one independent screenshot sample")
    samples = window(trace, tags, min(contacts(steps)))
    output.write_text("".join(f"{tag} {ms}\n" for tag, ms in samples))


@lru_cache
def host_tags(probe):
    """Use the linked function ranges, relative to the Mach-O header for ASLR."""
    symbols = subprocess.check_output(["nm", "-n", probe], text=True)
    base = int(one("image header", re.findall(r"^(\w+) . __mh_execute_header$", symbols, re.M)), 16)
    text = [(int(pc, 16) - base, name) for pc, name in re.findall(r"^([0-9a-f]+) [tT] (\S+)$", symbols, re.M)]
    ranges = {}
    for tag, suffix in (("shot", "15take_screenshot"), ("manual", "17manual_turn_input")):
        ranges[tag] = one(tag, [(lo, hi) for (lo, symbol), (hi, _) in zip(text, text[1:])
                                if symbol.endswith(suffix) and "xp_ffi" in symbol and lo < hi])
    return ranges


def replay(lines, ranges):
    values = []
    tags = []
    previous = 0
    for line in lines:
        tag, raw = line.split()
        ms = int(raw)
        if tag not in ranges or not previous <= ms < 2**32:
            raise ValueError("unknown caller or backward clock")
        values.extend((*ranges[tag], ms))
        tags.append(tag)
        previous = ms
    if not tags or tags[-1] != "shot" or "shot" in tags[:-1]:
        raise ValueError("missing, extra or reordered screenshot clock")
    return " ".join(map(str, values))


def feedback(log, path):
    """Check the synchronous capture, including the wait invisible in panel bytes."""
    start = f"screenshot begin {path}\n"
    if log.count("screenshot begin ") != 1 or start not in log:
        raise ValueError("screenshot source path differs")
    body, published, _ = log.split(start)[1].partition("screenshot published\n")
    if not published:
        raise ValueError("missing screenshot republication")
    trace = []
    for line in body.splitlines():
        if line.startswith("screenshot delay "):
            before, after = map(int, line.split()[2:])
            if after - before != 1000:
                raise ValueError(f"screenshot delay {after - before} ms, expected 1000")
            trace.append("delay")
        elif line.startswith(("request ", "screenshot ", "call xp_native_screen_replace_pending",
                              "call xp_native_source_publish", "call runtime.delay_ms", "call resources.screenshot_file")):
            trace.append(line)
    expected = ["call resources.screenshot_file", "call xp_native_screen_replace_pending", "request 2",
                "call runtime.delay_ms", "delay", "screenshot cleanup", "request 1", "call xp_native_source_publish"]
    if trace != expected:
        labels = ("file", "pending source", "Fast flash", "delay call", "delay", "cleanup", "Half restore", "publication")
        for event, label in zip(expected, labels):
            if event not in trace:
                raise ValueError(f"missing screenshot {label}")
        raise ValueError(f"screenshot feedback order differs: {trace}")


def compare(log, expected, actual):
    def picture(files):
        return one("screenshot BMP", [(path, data) for path, data, _ in files
                                      if path.startswith("/screenshots/") and path.endswith(".bmp")])

    path, bmp = picture(expected)
    saved, data = picture(actual)
    if saved != path:
        raise ValueError(f"screenshot path differs: expected {path}, got {saved}")
    if data != bmp:
        raise ValueError(f"screenshot BMP bytes differ: {path}")
    feedback(log, path)
