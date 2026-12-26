#!/usr/bin/env python3
"""Measure a command, compare gate runs, or append a run to a JSONL history."""
import argparse
import contextlib
import datetime
import fcntl
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time


def execute(argv, *, entry, capture=False, **kwargs):
    """Reap this child once. wait4 includes descendants reaped by the child."""
    with subprocess.Popen(argv, start_new_session=capture, **kwargs) as process:
        def reap():
            _, status, usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
            entry.update(exit_status=process.returncode, user_seconds=usage.ru_utime,
                         sys_seconds=usage.ru_stime,
                         cpu_seconds=round(usage.ru_utime + usage.ru_stime, 6),
                         peak_rss_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024))
            return process.returncode

        try:
            return reap()
        except KeyboardInterrupt:
            # A matrix starts separate capture and emulator processes.
            # Stop the group before the gate releases its slot.
            with contextlib.suppress(ProcessLookupError):
                if capture:
                    os.killpg(process.pid, signal.SIGKILL)
                else:
                    process.kill()
            if process.returncode is None:
                reap()
            raise


def aggregate(rows):
    return dict(cpu_seconds=round(sum(r["cpu_seconds"] for r in rows), 6),
                peak_rss_bytes=max((r["peak_rss_bytes"] for r in rows), default=0))


def finish(summary):
    """Include partial results after a failed gate. A failed spawn has no usage."""
    rows = []
    for name, stage in summary["stages"].items():
        if stage["result"] == "not_run" and not stage["commands"]:
            continue
        commands = [c for c in stage["commands"] if "cpu_seconds" in c]
        rows.append(dict(stage=name, result=stage["result"], seconds=stage["seconds"],
                         **aggregate(commands)))
    rows.sort(key=lambda row: -row["cpu_seconds"])
    summary["cost"] = dict(stages=rows, seconds=round(sum(r["seconds"] for r in rows), 3),
                           **aggregate(rows))
    print(f"{'stage':<18} {'CPU s':>11} {'wall s':>11} {'peak MiB':>10}  result")
    for row in rows + [dict(summary["cost"], stage="total", result=summary["result"])]:
        print(f"{row['stage']:<18} {row['cpu_seconds']:11.3f} {row['seconds']:11.3f} "
              f"{row['peak_rss_bytes'] / 2**20:10.1f}  {row['result']}")


def read_run(path):
    summary = json.loads((path / "summary.json" if path.is_dir() else path).read_bytes())
    if summary["result"] not in ("passed", "failed") or "cost" not in summary:
        raise ValueError(f"{path} has no completed cost report")
    cost = summary["cost"]
    for row in [cost, *cost["stages"]]:
        if not all(isinstance(row[key], (int, float)) for key in ("cpu_seconds", "seconds", "peak_rss_bytes")):
            raise ValueError(f"{path} has invalid cost data")
    return dict(revision=summary.get("revision"), result=summary["result"],
                image_bytes=summary["stages"].get("default", {}).get("after", {}).get("image"),
                **cost)


def compare(before, after):
    def index(run):
        return {row["stage"]: row for row in run["stages"]} | {"total": run}

    old, new = index(before), index(after)
    print("stage                 CPU before       after       delta   wall delta   peak Δ MiB  result")
    empty = dict(cpu_seconds=0, seconds=0, peak_rss_bytes=0)
    for name in sorted(old.keys() | new.keys(), key=lambda k: (k == "total", k)):
        a, b = old.get(name, empty), new.get(name, empty)
        result = ("added" if name not in old else "removed" if name not in new
                  else f"{a['result']} -> {b['result']}")
        print(f"{name:<18} {a['cpu_seconds']:13.3f} {b['cpu_seconds']:11.3f} "
              f"{b['cpu_seconds'] - a['cpu_seconds']:+11.3f} {b['seconds'] - a['seconds']:+12.3f} "
              f"{(b['peak_rss_bytes'] - a['peak_rss_bytes']) / 2**20:+12.1f}  "
              f"{result}")


def append(path, entry):
    entry["recorded_at"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
    with path.open("a", encoding="utf-8") as stream:
        fcntl.flock(stream, fcntl.LOCK_EX)
        stream.write(json.dumps(entry) + "\n")
        stream.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__, usage=(
        "%(prog)s [--log FILE] -- COMMAND [ARG ...]\n"
        "       %(prog)s compare BEFORE AFTER\n"
        "       %(prog)s [--log FILE] record RUN"))
    parser.add_argument("--log", type=Path, default=Path("cost.jsonl"))
    parser.add_argument("args", nargs=argparse.REMAINDER)
    opts = parser.parse_args()
    match opts.args:
        case ["--", program, *args]:
            entry = dict(argv=[program, *args], exit_status=None)
            start = time.monotonic()
            try:
                code = execute(entry["argv"], entry=entry)
            except OSError as error:
                print(error, file=sys.stderr)
                code = 127 if isinstance(error, FileNotFoundError) else 126
                entry.update(error=str(error), exit_status=code)
            finally:
                entry["seconds"] = round(time.monotonic() - start, 6)
                append(opts.log, entry)
            return code if code >= 0 else 128 - code
        case ["compare", before, after]:
            compare(read_run(Path(before)), read_run(Path(after)))
        case ["record", run]:
            append(opts.log, read_run(Path(run)))
        case _:
            parser.error("expected -- COMMAND, compare BEFORE AFTER or record RUN")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, TypeError) as error:
        sys.exit(f"cost: {error}")
