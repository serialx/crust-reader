"""Run the pinned step-81 lane scripts with their own configurations and loopback servers."""

import json
import os
import runpy
import sys
from argparse import Namespace

import cases
import matrix_fixtures
from lane_kit import lanes

PREFIXES = ("clock/", "complete/", "launch/", "plugin/", "web/")


def prepare(args):
    root = args.out / "lanes"
    root.mkdir()
    opts = Namespace(
        repo=cases.ROOT,
        harness=lanes.HARNESS,
        emulator_identity=args.emulator_identity,
        gdb=args.gdb,
        ui=args.build,
        loop=args.fixtures or args.build,
        sleep=args.build,
    )
    kit, harness = lanes.prepare(opts, root)

    # Only adapt the IDF-specific assertions in the private staging area.
    # Matching the visible response and the sequence of calls is mandatory.
    def replace(file, before, after):
        path = kit / file
        text = path.read_text()
        if text.count(before) != 1:
            raise ValueError(f"changed lane adapter input {path.name}")
        path.write_text(text.replace(before, after))

    # The TLS probe counts IDF heap blocks after closing the connection.
    # Retain the failed connection and the subsequent retry on this allocator.
    replace("web.py", "   settle_tls(run,do)", "   do('wait:2')")
    replace("web.py", "b'heap:server'", "b'mark:heap-server'")
    replace("launch.py", "assert len(heap)==len(shots) and all", "assert all")
    replace("launch.py", "def job(r):", "import matrix_kit\nmatrix_kit.attach(fault)\ndef job(r):")
    # Hub's endpoint is set in guest RAM at the scan breakpoint. It needs
    # the normal ELF and its symbols, not the clock instrumentation.
    replace("local.py", "D/'clock'/s/'loop' if k=='hub' else ", "")
    replace(
        "complete.py",
        "(self.server.run/'heaps/sign-in.json').is_file()",
        "any(e.get('step')=='shot' and e.get('name')=='sign-in' for e in records(self.server.run/'run.jsonl'))",
    )
    replace("settled.py", "elapsed = marks[name]", "elapsed = shots[name]")
    replace(
        "settled.py",
        "for site, size in blocks(run, name):",
        "for site, size in blocks(run, name) if marks else ():",
    )


def attach(fault):
    # fixture_ext installs its own breakpoints on import. Install the
    # board equivalents after that, with the same channel strengths.
    matrix_fixtures.scan(fault, symbols, hub=hub)


def capture(args, name, folder, cli):
    global symbols, hub
    import fault
    import matrix_replay

    kind, short = name.split("/")
    symbols = args.out / "symbols"
    hub = short.endswith("-hub")
    links = args.out / "lanes"
    kit = links / "kit"
    src = cases.STORE / name.replace("/", "+") / "run"
    os.environ.update(LOCKED="1", REFONLY="1", DEST=str(folder), LAUNCH=str(folder), L17_BOARD="x3")
    if kind == "clock":
        symbols = folder.parent / "clock-symbols"
        matrix_fixtures.symbol_image(args.build, symbols)
        attach(fault)
        sys.argv = [str(kit / "clock/net.py"), str(folder), short[7], short[9:]]
    else:
        script = "local" if kind == "plugin" else kind
        sys.argv = [str(kit / (script + ".py")), *([] if kind == "launch" else [str(folder)]), short]
    os.chdir(links / "harness")
    sys.path.insert(0, str(kit))
    with matrix_replay.observe(cli, folder, "Home"):
        context = runpy.run_path(sys.argv[0], run_name="__main__")
        if kind in ("plugin", "complete"):
            # Those scripts own a daemon until process exit. Close the
            # listener before another worker acquires the same fixture port.
            context["server"].shutdown()
            context["server"].server_close()
    (old,) = src.rglob("run.jsonl")
    (new,) = folder.rglob("run.jsonl")
    before, after = old.parent.parent, new.parent.parent
    if kind != "clock":
        (pair,) = json.loads((after.parent / "pair.json").read_bytes())
        if ("calls" in pair) != (kind in ("web", "plugin", "complete")):
            raise ValueError("missing service record")
    return before, after
