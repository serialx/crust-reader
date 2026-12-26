"""The first differing event, including task and lock state, is the verdict."""

import subprocess
import sys
from itertools import zip_longest

# Fault number, position, scenario, expected first event, observed first event.
FAULTS = {
    "setup": [
        (1, 44, "normal 0", "locale", "lock"),
        (2, 44, "upgrade 0", "lock", "timezone"),
    ],
    "route": [
        (3, 93, "priority 0", "path.empty", "back"),
        (4, 94, "priority 3", "recovery", "panic"),
    ],
    "vector": [(12, 2, "vector.failed 0", "try", "take")],
    "reentry": [
        (5, 21, "navigation 0", "give", "deliver"),
        (6, 24, "waiter 0", "notify", "power.give"),
        (7, 8, "navigation 2", "drop", "before"),
        (8, 11, "replacement 1", "copy.remove", "copy.close"),
        (9, 26, "adapter 2", "effect", "critical.enter"),
        (10, 11, "navigation 3", "rollback", "drained"),
        (11, 3, "ownership 0", "try", "take"),
    ],
}
COUNTS = {"setup": 232, "route": 136, "reentry": 20, "vector": 3}


def run(binary, suite, fault=0):
    result = subprocess.run([binary, suite, str(fault)], check=True, capture_output=True, text=True, timeout=10)
    return result.stdout.splitlines()


def first(expected, candidate):
    case = "start"
    position = 0
    for left, right in zip_longest(expected, candidate, fillvalue="<EOF>"):
        if left != right:
            return case, position + 1, left, right
        if left.startswith("@ "):
            case = left[2:]
            position = 0
        else:
            position += 1
    return None


def describe(diff):
    case, position, left, right = diff
    return f"{case} event {position}: {left} -> {right}"


def check_reference(suite, lines):
    cases = {}
    for line in lines:
        if line.startswith("@ "):
            case = line[2:]
            if case in cases:
                raise ValueError(f"duplicate case {case}")
            cases[case] = []
        else:
            cases[case].append(line)
            if line.startswith(("deadlock ", "unexpected.wait ")):
                raise ValueError(f"unexpected blocked task in {case}")
    if len(cases) != COUNTS[suite] + 1 or not lines[-1].startswith("end 0 0 0 t1 r0 m0 p0"):
        raise ValueError(f"incomplete {suite}: {len(cases)} including init, tail {lines[-1:]}")

    def require(case, *prefixes):
        pending = iter(cases[case])
        for prefix in prefixes:
            if not any(event == prefix or event.startswith(prefix + " ") for event in pending):
                raise ValueError(f"missing {prefix} in {case}")

    if suite == "setup":
        require("normal 0", "panic.sample", "rtc.magic", "rtc.magic 0 1", "gpio", "verify", "recovery.sample", "sd", "panic.dump", "read 0",
                "read 1", "timezone", "recents", "locale", "read 3", "read 4", "read 5", "read 6",
                "theme", "navigator", "subscriptions", "trusted", "ble", "light", "display", "boot")
        for i, store in enumerate([1, 3, 4], 1):
            require(f"upgrade {i}", f"save {store} {i} 0", "error", f"reboot {1 << store}", f"save {store} 1 1")
        require("eego.clean 0", "boot", "home 0 1")
        require("stale.cold 0", "display 0", "boot", "home 0 0")
        require("token.hook 0", "decode 5 1", "unlock 5", "save 5", "read 6")
        require("silent 3", "rtc.target 2", "rtc.payload 3", "rtc.magic 0 1", "rtc.target 0 1", "rtc.payload 0 1", "settings", "render", "notify 1", "consume",
                "gpio.update", "delay 10", "gpio.update", "suppress", "boot.input")
        require("sd.error 1", "display 1", "message", "return")
        require("wake 0", "verify 400 0", "recovery.sample 0", "trusted", "ble", "sd.sleep", "asleep")
        require("wake 33", "recovery.sample 1 1", "boot", "recovery")
    elif suite == "route":
        require("priority 12", "home")
        require("priority 20", "path.empty 0", "open", "render")
        require("priority 28", "settings 5")
        require("priority 36", "network 1")
        require("priority 44", "home")
        require("guards 7", "path.empty 0", "reader 1", "back 2 1", "home")
        require("guards 23", "path.empty 0", "reader 1", "count 0", "path.copy")
        require("restore 17", "show 1 1", "save 0", "frame.load 1", "frame.baseline", "open 1")
        require("copy.refusal 1", "new.refused 1", "fatal.new 1", "final 96 0 0")
        require("copy.refusal 2", "path.copy", "path.assign", "count.increment", "save", "new.refused 2",
                "fatal.new 2", "final 0 1 1")
        require("save.failure 0", "path.copy", "path.assign", "count.increment", "save 0 1 0", "open")
        require("reader.oom 0", "open", "refused", "error")
        require("home.oom 0", "home", "refused", "error")
    elif suite == "vector":
        require("init 0", "create 16384 1 1")
        require("vector.failed 0", "try 1", "recover 0", "give", "app.loop")
        require("vector.busy 0", "try 0", "app.loop", "give")
        require("vector.success 0", "try 1", "recover 1", "tokens", "request", "give", "app.loop")
    else:
        require("init 0", "create 10240 1 0")
        require("navigation 0", "result.begin", "publish", "give", "deliver", "enter 4", "enter 5")
        require("navigation 1", "cancel", "update")
        require("navigation 3", "reserve.denied", "reserve.failed", "give", "drop 3", "rollback", "suspend")
        require("ownership 0", "remote.input", "guarded", "try 0", "remote.result 0", "try 0", "idle.delay")
        require("waiter 0", "guarded", "consume 2", "wait.theme", "power.take", "invert", "render",
                "notify 1 1 1 t2 r2 m0 p1", "power.give", "give", "drain.logs")
        require("adapter 1", "current 0", "request", "gate 0 0")
        require("adapter 2", "failed", "effect 1", "published", "hit")
        require("replacement 1", "copy.replace 2 3 0", "copy.remove 2", "copy.files 77 0")


def main(suite, reference, live, planted):
    expected = run(reference, suite)
    check_reference(suite, expected)
    diff = first(expected, run(live, suite))
    if diff:
        raise SystemExit("live mismatch: " + describe(diff))
    print(f"{suite}: {COUNTS[suite]} cases, {len(expected)} lines equal")
    for fault, position, scenario, before, after in FAULTS[suite]:
        diff = first(expected, run(planted, suite, fault))
        if diff is None:
            raise SystemExit(f"fault {fault} escaped")
        print(f"fault {fault}: {describe(diff)}")
        if (diff[0], diff[1], diff[2].split()[0], diff[3].split()[0]) != (scenario, position, before, after):
            raise SystemExit(f"fault {fault} detected at the wrong event")


if __name__ == "__main__":
    main(*sys.argv[1:])
