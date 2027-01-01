"""Reuse the recorded inputs of the offline lanes and run live service fixtures."""

import argparse
import fcntl
import json
import re
import runpy
import subprocess
import tempfile
from contextlib import contextmanager, nullcontext
from functools import partial
from pathlib import Path

import cases
import fault
import guard_pair
import matrix_fixtures
import matrix_kit
import opds_download
import plugin_service
import receipts
import stored_card
import sync_lane
from lane_kit.B.E.fat35 import stored_files


def read(path):
    return json.loads(path.read_bytes())


def is_guard(name):
    return (cases.STORE / name.replace("/", "+") / "all-files.json").exists()


@contextmanager
def reserve(args, name):
    # Some fixture manifests on the card contain their listener port.
    # Reserve that port before asking for a (possibly different) free slot.
    lock = None
    # A focused run and a longer run in the same emulator pool may own
    # different output folders while sharing the same local listeners.
    pool = Path(tempfile.gettempdir())
    if is_guard(name) and name.startswith(("sync/", "service/", "opds/", "exercise/", "web/")):
        number = read(cases.STORE / name.replace("/", "+") / "val.json")["slot"]
        if number not in range(1, 13):
            raise ValueError("invalid fixture port index")
        kind = name.partition("/")[0]
        group = kind + str(number) if kind in ("service", "sync") else "opds"
        lock = pool / ("crust-" + group + ".port")
    elif name.startswith(("launch/", "plugin/", "complete/", "clock/", "web/", "opds/")):
        lock = pool / "crust-lane.port"
    with lock.open("a") if lock else nullcontext() as port:
        if port:
            fcntl.flock(port, fcntl.LOCK_EX)
        with receipts.slot(range(args.slots, 0, -1)):
            yield


def seed_asset(old, folder, source):
    public = (cases.ROOT / "test").resolve()
    recorded = folder.resolve()
    path = Path(source)
    if not path.exists() or not path.resolve().is_relative_to(public):
        found = list(old.rglob(path.name)) or list(folder.rglob(path.name))
        (path,) = found
    if not any(path.resolve().is_relative_to(root) for root in (public, recorded)):
        raise ValueError("asset outside the public fixture or recording")
    return path


def replay(args, name, ref, here, cli):
    # The warm recordings also contain the cold pass used to make a cache.
    # Use the card staged for the actual comparison, including that cache.
    folder = ref / "run" if name.startswith("warm/") else ref
    (meta,) = folder.rglob("run.jsonl")
    old = meta.parent.parent
    with meta.open() as log:
        cfg = json.loads(log.readline())
    here.mkdir()
    lines = (old / "run/script.txt").read_text().splitlines()
    (here / "steps").write_text("".join(t + "\n" for t in lines if not t.startswith("heap:")))
    image = here / "input.img"
    puts = [(seed_asset(old, folder, p["host"]), p["card_dir"]) for p in cfg["card"].get("staged", [])]
    if puts:
        stored_card.seed(cli["cli"], image, puts)
    else:
        subprocess.run(["cp", "-c", old / "input.img", image], check=True)
    cmd = [
        cli["cli"],
        "run",
        args.build,
        "--machine",
        name.split("/")[1][:2],
        "--qemu",
        Path(cli["qemu"]).parent,
        "--sleep",
        "off",
        "--rtc",
        "2026-01-01T09:00:00",
        "--timeout",
        "90",
        "--input-quiet",
        str(cfg["pacing"]["input_quiet_ms"]),
        "--out",
        here / "run",
        "--script",
        here / "steps",
        "--sd",
        image,
        "--qemu-arg=-plugin",
        f"--qemu-arg={cli['wire_plugin']},out={here}/wire",
    ]
    with (here / "stdout").open("w") as out, (here / "stderr").open("w") as err:
        if matrix_fixtures.go(cmd, args.build, here, out, err, name, args.gdb):
            raise ValueError("emulator failed")
    return old, here


def adapt(cmd, cli, out, ready, name=None):
    if not isinstance(cmd, list) or len(cmd) < 2:
        return
    if cmd[1] == "do":
        cmd[:] = ["mark:heap-" + t[5:] if str(t).startswith("heap:") else t for t in cmd]
    if cmd[1] != "run" or "--script" not in cmd:
        return
    if "--trace" in cmd:
        cmd.remove("--trace")
    script = Path(cmd[cmd.index("--script") + 1])
    # A local server runs in wall time. Fast-forwarding a waiting guest
    # can use its entire HTTP timeout before the reply reaches the reader.
    reader = name == "service/x3-o0-d0-reader"
    online_sync = "--wifi" in cmd and (name or "").startswith("sync/")
    if online_sync or reader or name == "opds/x3-o0-d0-cancel":
        cmd[cmd.index("--sleep") + 1] = "on"
    reopens_book = name in (
        "sync/x3-o0-d0-server-ahead", "sync/x3-o0-d0-device-ahead",
        "sync/x3-o0-d0-first", "sync/x3-o0-d0-pull", "sync/x3-o0-d0-push",
    )
    steps = script.read_text().splitlines()
    lines = []
    for i, line in enumerate(steps):
        # Wait after the last choice. The display can be quiet while the
        # reader opens, or between the first page and the restored page.
        if reopens_book and line.startswith("wait-quiet:") and steps[i + 1:i + 2] == ["shot:end"]:
            lines.extend([
                "wait-log:Entering activity: EpubReader",
                "wait-log:Rendered page in",
                "wait-log:Going to low-power mode",
            ])
        # With SD menu fonts the panel can be quiet for a second while
        # the reader is still drawing the page after leaving the menu.
        if line == "shot:bookmark-saved":
            lines.append("wait-log:Rendered page in")
        if line == "ready":
            line = "wait-log:" + ready + " bands="
        # The server fixture needs a marker before issuing client requests.
        # The IDF heap inspector cannot interpret the esp-hal allocator.
        if line.startswith("heap:"):
            line = "mark:heap-" + line[5:]
        lines.append(line)
    if reader:
        # Expire the initial RTC sample at Home, outside the timed session.
        lines.insert(lines.index("press:confirm"), "wait:10")
    script.write_text("\n".join(lines) + "\n")
    if "--wifi" in cmd and not any("access-points" in str(t) for t in cmd):
        cmd += ["--qemu-arg=-global", "--qemu-arg=esp32_wifi.access-points=on"]
    if "--qemu-arg=-plugin" not in cmd:
        cmd += ["--qemu-arg=-plugin", f"--qemu-arg={cli['wire_plugin']},out={out}/wire"]


@contextmanager
def observe(cli, out, ready, name=None):
    original = subprocess.Popen

    class Runner(original):
        def __init__(self, cmd, *a, **kw):
            adapt(cmd, cli, out, ready, name)
            super().__init__(cmd, *a, **kw)

    subprocess.Popen = Runner
    try:
        yield
    finally:
        subprocess.Popen = original


def guard(args, name, ref, here, cli):
    kind, short = name.split("/")
    action = short[9:]
    number = read(ref / "val.json")["slot"]
    ready = "PluginHubInstall" if kind == "service" and action in ("cut", "download") else "Home"
    with observe(cli, here, ready, name):
        if kind == "service":
            result = plugin_service.run(cli, args.build, here, 19300 + number, action)
            drf = re.findall(r"X3_DRF \(\d+ ms\)", (here / "run/log.txt").read_text())
            if len(drf) != result["triggers"] or len(drf) != len(result["controller"]):
                raise ValueError("inconsistent refresh counts")
            plugin_service.validate(action, dict(result, refreshes=drf))
        elif kind == "sync":
            sync_lane.run(args.build, cli, here, action, 19700 + number)
        else:
            port = opds_download.resolve_port(opds_download.DEFAULT_PORT, number)
            if kind == "opds":
                opds_download.run(args.build, cli, here, short[:2], int(short[7]), action, args.gdb, port)
            else:
                opts = argparse.Namespace(case=name, gdb=args.gdb, port=port)
                guard_pair.observe = partial(guard_pair.observe, check_heap=False)
                fault.run_with_breakpoint = partial(fault.run_with_breakpoint, esp_hal=True)
                guard_pair.run(opts, args.build, here, cli)
    return ref, here


def sync_calls(before, after):
    # compared() already verified the upload against the actual card.
    # Use the same two admissible durations as the product's sync lane.
    def request_log(record):
        return {key: record[key] for key in ("case", "calls")}

    try:
        sync_lane.compare(request_log(before), request_log(after))
    except ValueError:
        return False
    return True


def inventory(name, ref, old, here):
    expected = ref.parent.parent / "results" / (ref.name + ".json")
    if expected.exists():
        left = read(expected)["files"]
        right = stored_files(stored_card.files35(here))["files"]
    elif (ref / "all-files.json").exists():
        left = read(ref / "all-files.json")
        right = stored_card.inventory(stored_card.files35(here))
    else:
        raise ValueError("no stored files")
    calls = True
    if expected.exists():
        recorded = read(expected)
        if "calls" in recorded:
            calls = recorded["calls"] == read(here.parent / "pair.json")[0]["calls"]
        if "packets" in recorded:
            calls = recorded["packets"] == read(here / "packets.json")
    if (old / "calls.json").exists():
        calls = calls and read(old / "calls.json") == read(here / "calls.json")
    if name.startswith("sync/"):
        a, b = read(ref / "compared.json"), sync_lane.compared(here)
        calls = sync_calls(a, b)
        left.update(a["files"])
        right.update(b["files"])
    elif name.startswith("service/"):
        a, b = read(ref / "result.json"), read(here / "result.json")
        calls = a["calls"] == b["calls"]
        left.update(a["files"])
        right.update(b["files"])
    if name == "exercise/x3-outbox-rotate":
        path = "/.plugins/sample/events.jsonl"
        for table, raw in ((left, (ref / "events.jsonl").read_bytes()), (right, card_data(here, path))):
            if stored_card.digest(raw) != table[path]:
                raise ValueError("unverified event log")
            table[path] = stored_card.digest(plugin_service.queue_bytes(raw))
    if name == "exercise/x3-epub-png-cover":
        # The cover key contains the modification time assigned by sd put.
        # The path in recent.json must name the very same thumbnail.
        for table, raw in (
            (left, (ref / "saved-recent.json").read_bytes()),
            (right, card_data(here, "/.crosspoint/recent.json")),
        ):
            (thumb,) = (key for key in table if key.endswith("/thumb_245.bmp"))
            if stored_card.digest(raw) != table["/.crosspoint/recent.json"]:
                raise ValueError("unverified cover record")
            target = thumb.replace("245.bmp", "[HEIGHT].bmp").encode()
            if raw.count(target) != 1:
                raise ValueError("unexpected thumbnail path")
            normalized = re.sub(r"_\d+/thumb_", "_MTIME/thumb_", thumb)
            table[normalized] = table.pop(thumb)
            table["/.crosspoint/recent.json"] = stored_card.digest(raw.replace(target, normalized.encode()))
    changed = []
    left, before = stored_card.split_screenshots(name, left)
    right, after = stored_card.split_screenshots(name, right)
    if before != after:
        changed.append("/screenshots/")
    changed.extend(k for k in left.keys() | right.keys() if left.get(k) != right.get(k))
    return sorted(changed), calls


def card_data(here, path):
    (raw,) = (data for key, data, _ in stored_card.files35(here) if key == path)
    return raw


def capture(args, name, root, cli):
    ref = cases.STORE / root.name
    out = root / "capture"
    if is_guard(name):
        return guard(args, name, ref, out, cli)
    if name.startswith(matrix_kit.PREFIXES):
        return matrix_kit.capture(args, name, out, cli)
    if name.startswith("opds/"):
        from urllib.parse import urlsplit

        runpy.run_path(str(cases.SCREENS / "lane_kit/opds/search.py"))
        (old,) = ref.rglob("run.jsonl")
        old = old.parent.parent
        port = urlsplit(read(old / "config/opds.json")["servers"][0]["url"]).port
        if port is None or not 1024 < port < 65536:
            raise ValueError("invalid recorded OPDS port")
        with observe(cli, out, "Home"):
            opds_download.run(args.build, cli, out, "x3", 0, "search", args.gdb, port)
        return old, out
    return replay(args, name, ref, out, cli)
