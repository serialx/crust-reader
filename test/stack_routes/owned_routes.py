"""Read the charged chains of a completed default stack audit, including ties."""

from collections import Counter
from hashlib import sha256
import json
from pathlib import Path

import budgets
from linked import require
import popup_layer
import replay

DATA = Path(__file__).parent / "data"
WORK = "stack/candidate/default/"
PROTECTED = {
    "Dictionary forward": "d1-forward-b1-definition-parser-step-metric-0",
    "Dictionary recovery": "d1-recover-b1-definition-parser-step-metric-0",
    "Definition header": "o4b-definition-header-theme",
    "Bookmark header": "owned-list-header-bookmarks",
    "Keyboard truncation": "rust-keyboard-sdk-key-truncate-sd-open",
    "Keyboard measurement": "rust-keyboard-sdk-key-measure-sd-open",
    "Cover + Custom fallback": "cover -> custom/source open/fatal",
}


def names(row):
    return tuple(frame["name"] for frame in row["frames"])


def charged(chain, restored):
    return tuple(a for a, b in zip(chain, chain[1:]) if (a, b) not in restored) + (chain[-1],)


def dispatches_by_pc(data):
    return {site["pc"]: (site["kind"], site["mode"])
            for group in data["sites"].values() for site in group}


def replay_identity(row, common, dispatches):
    prefix = row["prefix"]
    # Distinguish an empty prefix from one with no surviving names.
    stable = tuple(name for name in prefix if name in common) if prefix else None
    return row["task"], stable, dispatches.get(row["pc"]), tuple(sorted(row["targets"]))


def stable_prefixes(outputs):
    """Settle equally frequent full identities before pairing changed callbacks."""
    audits = [json.loads((out / "replay-stack.json").read_bytes()) for out in outputs]

    def frequencies(data):
        return Counter(name for row in data["routes"] for name in row["prefix"])

    left, right = map(frequencies, audits)
    common = {name for name in left if left[name] == right[name]}

    def identities(data):
        dispatches = dispatches_by_pc(data)
        return Counter(replay_identity(row, common, dispatches) for row in data["routes"])

    before, after = map(identities, audits)
    settled = {identity for identity in before if before[identity] == after[identity]}
    return common, settled


def check_resident(stack, resident):
    """The same pairing must apply to both modes, even when their charges differ."""
    require(len(stack) == len(resident), "Different replay row counts across modes")
    for index, (a, b) in enumerate(zip(stack, resident)):
        require(all(a[field] == b[field] for field in ("task", "prefix", "pc"))
                and a["targets"].keys() == b["targets"].keys(),
                f"Different replay dispatch across modes at row {index}")


def replay_sites(routes, mode, pairing, dispatches):
    """Number settled rows and fallback rows independently in audit order."""
    common, settled = pairing
    counts = Counter()
    for index, row in enumerate(routes):
        full = replay_identity(row, common, dispatches)
        task, stable, dispatch, targets = full
        # JSON null marks a fallback and cannot equal a target list, even [].
        identity = (stable, dispatch, targets if full in settled else None)
        group = sha256(json.dumps(identity).encode()).hexdigest()[:24]
        counts[task, group] += 1
        yield index, row, f"{mode}/site/{task}/{group}/{counts[task, group]}"


class Bounds:
    def __init__(self, *, prior=False):
        self.prior = prior
        self.rows = {}
        self.sites = {}
        self.site_details = {}

    def add(self, key, total, limit, chain):
        """Do not let one equal winner conceal another owner's frame."""
        old = self.rows.get(key)
        if old is None or total > old[0]:
            self.rows[key] = total, limit, [chain]
        elif total == old[0] and chain not in old[2]:
            old[2].append(chain)

    def replays(self, data, mode, limits, restored, extend, pairing, dispatches=None):
        joins = {}
        for key, match in data["matched"].items():
            for index in match.get("ties", [match["replay"]]):
                joins.setdefault(index, []).append(key)
        for index, row, site in replay_sites(data["routes"], mode, pairing, dispatches or {}):
            task = row["task"]
            prefix = row["prefix"]
            self.sites[site] = index
            self.site_details[site] = index, task, row["pc"], tuple(prefix[-3:])
            for target, value in row["targets"].items():
                tail = data["tails"][value["tail"]]
                chain = extend(charged(prefix + tail["chain"], restored), "returning", tail["extra"])
                total = value["total"]
                route = budgets.replay_route(row, target)
                # Step 80 called the dispatcher directly from event. Match the
                # full old prefix only for naming. Keep every charged frame.
                if self.prior and target == "xp_manual_sync_replay" and "xp_ui_koreader_sync" in prefix:
                    i = prefix.index("xp_ui_koreader_sync")
                    if i and prefix[i-1] == "<xp_ffi::app::epub::manual_sync::ManualSync>::event":
                        route = budgets.JOINED.get((task, tuple(prefix[:i] + prefix[i+1:]), target))
                limit = limits[task]
                if route:
                    limit = (budgets.LOOP if task == "loop" else budgets.RENDER)[route]
                    self.add(f"{mode}/named/{task}/{route}", total, limit, chain)
                self.add(f"{site}/{target}", total, limit, chain)
                self.add(f"{mode}/maximum/{task}/{target}", total, limits[task], chain)
                for key in joins.get(index, ()):
                    label = key.split("/", 1)[1]
                    cap = limit if budgets.replay_alias(label, row) else budgets.combined_limit(label, task, limits)
                    if not key.startswith("native-text-observe/"):
                        self.add(f"{mode}/combined/{label}", total, cap, chain)
                    self.add(f"{mode}/inclusive/{key}", total, cap, chain)
                for lane, owner in popup_layer.LANES.items():
                    if owner in prefix and popup_layer.layered(prefix):
                        self.add(f"{mode}/popup/{task}/{lane}", total, limits[task], chain)


def read(out, digest, pairing, *, prior=False):
    result = Bounds(prior=prior)
    add = result.add

    def load(file):
        data = json.loads((out / (file + ".json")).read_bytes())
        require(data.get("elf", data.get("elf_sha256")) == digest, f"Wrong ELF for {out}/{file}")
        return data

    summary = load("summary")
    physical = load("sleep/RESULT")
    sizes = {row["name"]: row["frame"] for row in physical["functions"]}

    def extend(chain, kind, extra=None):
        root = chain[-1]
        if root in physical["roots"]:
            suffix = physical["roots"][root][kind]
            if extra is None or extra + sizes[root] == suffix["bytes"]:
                return tuple(chain[:-1]) + tuple(suffix["chain"])
        return tuple(chain)

    selected = load(WORK + "selected-production-chains")["routes"]
    baseline = json.loads((DATA / "totals.json").read_bytes())["routes"]
    for key, row in selected.items():
        limit = replay.LIMITS.get(row["task"])
        if limit is None:
            limit = baseline[key] + 16  # inherited QR exception
        add(key, row["total"], limit, names(row))
    for name, rows in load("sleep-continuations")["rows"].items():
        for kind, row in rows.items():
            key = name + "/" + kind
            limit = 8384 if key in budgets.OVERRUN else 8192
            add(key, row["total"], limit, extend(row["chain"], kind))

    simple = load("simple-screen-stack")
    restored = {(r["caller"], r["callee"]) for r in simple["restored"]}
    for name, row in simple["routes"].items():
        chain = charged(row["chain"], restored)
        kind = "fatal" if name.endswith("/fatal") else "returning"
        for key in ("screen/" + name, "screen-peak/" + row["task"]):
            add(key, row["total"], row["total"] + row["margin"], extend(chain, kind))
    for index, row in enumerate(load("xtc-chapters")["routes"]):
        key = f"xtc-chapters/{row['task']}/{row['name']}"
        limit = replay.LIMITS[row["task"]] - budgets.RESERVE
        chain = tuple(row["chain"])
        add(key, row["total"], limit, chain)
        add(key + "/" + str(index), row["total"], limit, chain)

    stored = load("replay-stack")
    restored = set(map(tuple, stored["restored"]))
    # Both modes use the same linked sites. Only the stack file lists them.
    dispatches = dispatches_by_pc(stored)
    for mode, limits in (("stack", budgets.ALL), ("resident", budgets.IN_MEMORY)):
        data = stored if mode == "stack" else load("replay-resident")
        if mode == "resident":
            check_resident(stored["routes"], data["routes"])
        result.replays(data, mode, limits, restored, extend, pairing, dispatches)
        for key, match in data["matched"].items():
            total, limit, paths = result.rows["screen/" + key]
            require(total == match["before"], f"Unmatched screen {key}")
            for path in paths:
                add(f"{mode}/inclusive/{key}", total, limit, path)
            require(result.rows[f"{mode}/inclusive/{key}"][0] == match["total"], f"Unmatched join {key}")
        for key, row in load("text-paint-" + mode)["routes"].items():
            if row["task"] not in limits:
                continue
            named = budgets.KEYBOARD.get(key.removeprefix("inherited/"))
            cap = named or limits[row["task"]]
            chain = extend(row["chain"], "returning", row["terminal_extra"])
            add(f"{mode}/text/{key}", row["total"], cap, chain)
            screen = budgets.text_screen(row["chain"]) + (f" [{key}]" if named else "")
            add(f"{mode}/text-peak/{row['task']}/{screen}", row["total"], cap, chain)

    for name, row in summary["replay_ceilings"].items():
        key = "stack/" + ("" if name.startswith("combined/") else "named/") + name
        require(result.rows[key][:2] == (row["total"], row["ceiling"]), f"Unmatched replay {name}")
    wifi = load(WORK + "wifi-prefixes")["routes"]
    metadata = load("metadata/RESULT")
    spec = json.loads(Path(__file__).with_name("x3-default-sleep-event.json").read_bytes())
    prefix = json.loads((out / "SLEEP-STACK.json").read_bytes())["candidate"]
    require(prefix["elf_sha256"] == digest, "Wrong metadata prefix")
    for name, (value, limit) in summary["protected"].items():
        if name in PROTECTED:
            key = PROTECTED[name]
            candidates = [result.rows[key]]
            joined = result.rows.get("stack/combined/" + key)
            if joined and name != "Cover + Custom fallback":
                candidates.append(joined)
            chains = [chain for total, _, winners in candidates if total == value for chain in winners]
        elif name == "File GET maximum":
            keys = json.loads((out / (WORK + "file-get-bindings.json")).read_bytes())["routes"]
            chains = [names(selected[key]) for key in keys if selected[key]["total"] == value]
        elif name in ("Wi-Fi fatal measurement", "Wi-Fi fatal raster"):
            row = wifi["wifi" if name.endswith("raster") else "wifi_measure"]
            chains = [names(row)]  # suffix is a fixed charge, checked by wifi_suffix
        elif name == "Sleep-entry plugin metadata fatal":
            tail = metadata["roots"][spec["metadata_continuation"]]["fatal"]["chain"]
            chains = [names(prefix["branches"]["emitter"]) + tuple(tail)]
        else:
            raise ValueError(f"Unrecognized protection: {name}")
        require(chains, f"No chain for protection: {name}")
        for chain in chains:
            add("protected/" + name, value, limit, chain)
    return result
