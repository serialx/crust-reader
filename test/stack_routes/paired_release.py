"""Shadow the X3 default stack inventory on a second linked image.

Run with --default DEFAULT.elf --release RELEASE.elf --out NEW_DIRECTORY.
Supply --default-audit and --release-audit to reuse stock audit directories
for these exact images. Release may stop after linked extraction. In that
case we can price default witnesses, but cannot claim release-only coverage.

The two tests are deliberately separate. A ratchet is a policy on default
routes. Physical usage includes the task wrapper even on sleep branches.
A gap carries forward the old charge and prevents a passing verdict. Source
bindings are inherited hypotheses. indirect.tsv is the remaining PC inventory,
including register jumps that might be local switches. This is no substitute
for running audit.py or proving an indirect dispatch on the release image.

physical.tsv and the task files are ordered by physical spare. witnesses.tsv
retains every individual replay target before grouping. Exit 0 means the
paired checks found no gap or excess and a release summary was available,
1 reports findings, 2 indicates unusable evidence or command arguments.
"""

import argparse
from collections import Counter, defaultdict
import csv
from dataclasses import dataclass, replace
from functools import cache
import json
from pathlib import Path
import re
import subprocess
import sys

import budgets
from graph_inventory import graph, reachable
import linked
import popup_layer
import replay
from screen_stack import Image
import wifi_suffix

HERE = Path(__file__).resolve().parent
WORK = Path("stack/candidate/default")
STACK = {"loop": 16384, "render": budgets.RENDER_STACK}
WRAPPER = "vPortTaskWrapper"
OUTLINE = "OUTLINED_FUNCTION_"
PNG = "PNG Context input callback from PngToFramebufferConverter.cpp"
VALUE = "<xp_ffi::json::Value>::"
MASK = "xp_ffi::plugin::metadata_mask"
VISITOR = VALUE + "unique_members::<" + MASK + "::{closure#0}>"
KEPT = "xp_reader_list_kept_rows"
PLANE = "<xp_display::ultrachip::x3::Uc8279X3>::plane::<&xp_ffi::display::DisplayBus>"
PAINT = "<xp_ffi::display_source::DisplaySource as xp_display::frame::Source>::paint"
IMAGE_DROP = "core::ptr::drop_glue::<xp_ffi::app::viewer::device::rows::Image>"
OWNED_DROP = "core::ptr::drop_glue::<xp_ffi::app::viewer::device::pages::Owned>"
BOX_DROP = "core::ptr::drop_glue::<alloc::boxed::Box<xp_ffi::app::viewer_page::Page>>"


def read(path):
    return json.loads(path.read_bytes())


def require(ok, message):
    if not ok:
        raise ValueError(message)


def prepare(elf, directory, cached, prefix, role):
    """Keep the stock audit and its failure log intact. Never write into a cache."""
    root = cached or directory / role
    if not cached:
        with (directory / (role + ".log")).open("w") as log:
            result = subprocess.run([sys.executable, HERE / "audit.py", "--elf", elf,
                                     "--out", root, "--tool-prefix", prefix],
                                    stdout=log, stderr=subprocess.STDOUT)
        require(not result.returncode or role == "release", "Default gate failed. See default.log")
    work = root / WORK
    digest = linked.digest(elf)
    require(read(work / "inspection.json")["elf_sha256"] == digest
            and linked.digest(work / "firmware.elf") == digest, f"Mixed {role} ELF and audit")
    for mode in ("sleep", "metadata"):
        target = root / mode / "RESULT.json"
        if not target.exists():
            require(not cached, f"Missing {target}. Run physical.py for {mode}")
            subprocess.run([sys.executable, HERE / "physical.py", "--image", work,
                            "--fatal", HERE / "data" / (mode + "-bounds.json"),
                            "--out", root / mode, *(["--metadata"] if mode == "metadata" else [])],
                           check=True, stdout=subprocess.DEVNULL)
    if not (root / "SLEEP-STACK.json").exists():
        require(not cached, f"Run metadata.py on {root}")
        subprocess.run([sys.executable, HERE / "metadata.py", root], check=True, stdout=subprocess.DEVNULL)
    return root


class Model:
    def __init__(self, root):
        self.root = root
        work = root / WORK
        rows, self.edges, unknown, blocks = graph(work)
        self.frame = {n: row["frame"] for n, row in rows.items()}
        self.alias = linked.aliases(work, read(work / "inspection.json")["frames"])
        self.spellings = defaultdict(set)
        for alias, primary in self.alias.items():
            self.spellings[primary].add(alias)
        self.image = Image(work)
        # rust_sleep.py gives a synthetic name to one of two private read
        # callbacks. Match the actual store to XpPngServices.read at +4.
        install = next(body for n, body in blocks.items() if n.startswith("PngToFramebufferConverter::lendOverlay("))
        site = re.search(r"addi\s+(\w+),.* # (\w+) <\(anonymous namespace\)::read\(void.*\n.*\bsw\s+\1,4\(", install)
        if site:
            with (work / "resolved-calls.jsonl").open() as stream:
                thunk = next(r for r in map(json.loads, stream) if r["address"] == site[2])
            self.frame[PNG] = thunk["frame"]
            self.edges[PNG] = {c["name"] for c in thunk["calls"] if c["name"] in rows}
        self.indirect = defaultdict(set)
        for n, calls in unknown.items():
            self.indirect[n].update((c["pc"], c["op"]) for c in calls)
        for n, body in blocks.items():
            for pc, reg in re.findall(r"^(\w+):[^\n]*\bjr\s+([^#\n]+)$", body, re.M):
                if reg != "ra" and not (reg == "t0" and n.startswith(OUTLINE)):
                    self.indirect[n].add((pc, "jr " + reg))
        self.sleep = self.load("sleep/RESULT")
        self.metadata = self.load("metadata/RESULT")
        self.branches = self.load("SLEEP-STACK", "candidate")["branches"]
        self.seeds = defaultdict(set)
        self.bind_plane()

    def bind_plane(self):
        """x3.rs:83 takes a dyn Source. A specialized plane can take paint in a3."""
        body = self.image.blocks.get(PLANE, "")
        if PAINT in self.edges.get(PLANE, ()):
            return
        site = re.search(r"\bmv\s+s2,a3\n((?:[^\n]+\n)*?)(\w+):.*\bjalr\s+s2$", body, re.M)
        if not site or re.search(r"\s\w+\s+s2,", site[1]):
            return
        calls = []
        for n, edges in self.edges.items():
            if PLANE in edges:
                lines = self.image.blocks[n].splitlines()
                calls.extend(lines[i-4:i] for i, line in enumerate(lines)
                             if line.endswith("<" + PLANE + ">") and re.search(r"\bjalr?\s", line))
        if calls and all(len(c) == 4 and c[0].endswith("<" + PAINT + ">")
                         and re.search(r"\baddi\s+a3,", c[0])
                         and all(re.search(r"\b(?:mv|li)\s+a[012],", l) for l in c[1:]) for c in calls):
            self.edges[PLANE].add(PAINT)
            self.indirect[PLANE].discard((site[2], "jalr"))

    def load(self, name, key=None):
        data = read(self.root / (name + ".json"))
        if key:
            data = data[key]
        require(data.get("elf", data.get("elf_sha256")) == self.image.digest, f"Mixed image in {name}")
        return data

    @cache
    def restored(self, caller, target):
        if caller not in self.image.blocks or target not in self.image.outgoing(caller):
            return False
        self.image.edge(caller, target)
        self.image.prove_restored(caller, target)
        return (caller, target) in self.image.restored

    def sites(self, task):
        for n in sorted(reachable(self.edges, self.seeds[task])):
            for pc, op in sorted(self.indirect.get(n, ())):
                yield pc, op, n


@dataclass(frozen=True)
class Change:
    delta: int = 0
    changes: tuple = ()
    gaps: tuple = ()

    def __add__(self, other):
        return Change(self.delta + other.delta, self.changes + other.changes, self.gaps + other.gaps)


class Pair:
    def __init__(self, default, release):
        self.a, self.b = default, release
        self.mapping = set()
        self.restored = set()
        self.kept = {}
        self.sources = defaultdict(set)

    @cache
    def bridge(self, caller, target):
        """A direct edge can acquire one or two out-of-line helpers."""
        edges = self.b.edges
        # The SDK File GET abort callback uses std::function<bool ()>.
        # Release may move the slot-12 dispatch out of isAborted. Keep the
        # inherited callback hypothesis and charge the full operator frame.
        wrapper = "std::function<bool ()>::operator()() const"
        if (caller.startswith("freeink::SecureHttpClient::isAborted(")
                and target.startswith("std::_Function_handler<bool (), httptransfer::")
                and wrapper in edges[caller]
                and re.search(r"lw\s+(\w+),12\(a0\)\n[^\n]+\bjr\s+\1$", self.b.image.blocks[wrapper], re.M)):
            return (wrapper,)
        via = [(n,) for n in edges[caller] if target in edges[n]]
        if not via:
            via = [(n, m) for n in edges[caller] for m in edges[n] if target in edges[m]]
        return via[0] if len(via) == 1 else ()

    def viewer_drop(self):
        """Image drops its pixels after the strip (viewer/device/rows.rs:107–111).

        pages.rs:13 wraps Box<Page>. At step 54 the default tail at
        42275714 names Box, the release tail at 421e6914 names Owned.
        Both release bodies must be zero-frame jumps to the same outline
        (4221b22c). The walk prices the shared body separately.
        """
        a, b = self.a, self.b
        if (BOX_DROP not in a.edges.get(IMAGE_DROP, ()) or BOX_DROP in b.edges.get(IMAGE_DROP, ())
                or OWNED_DROP not in b.edges.get(IMAGE_DROP, ())):
            return False
        jumps = []
        for name in (OWNED_DROP, BOX_DROP):
            body = b.image.blocks.get(name, "")
            jump = re.fullmatch(r"[^\n]*\n\w+:\s+\w+\s+j\s+(\w+) <(OUTLINED_FUNCTION_\d+)>\s*", body)
            if not jump or b.frame.get(name) != 0 or b.edges.get(name) != {jump[2]}:
                return False
            jumps.append(jump.groups())
        return jumps[0] == jumps[1]

    @cache
    def name(self, n, caller, target):
        if n == BOX_DROP and caller == IMAGE_DROP and self.viewer_drop():
            return OWNED_DROP
        if n.startswith(OUTLINE):
            if self.a.image.digest == self.b.image.digest and n in self.b.frame:
                return n
            # LLVM helper numbers are local to a link. Use both neighbours.
            choices = [c for c in self.b.edges.get(caller, ()) if c.startswith(OUTLINE)
                       and (not target or target in self.b.edges[c])]
            return choices[0] if len(choices) == 1 else None
        if n in self.b.frame:
            return n
        candidates = {self.b.alias.get(k, k) for k in self.a.spellings.get(n, set()) | {n}
                      if k in self.b.frame or k in self.b.alias}
        return next(iter(candidates)) if len(candidates) == 1 else None

    def walk(self, task, path, restore=False):
        """Map an ordered chain. Never subtract a missing body on name evidence alone."""
        a, b = self.a, self.b
        a.seeds[task].update(path)
        mapped = []
        gaps, changes, pending = [], [], []
        for i, n in enumerate(path):
            prev = mapped[-1][0] if mapped else None
            child = path[i+1] if i+1 < len(path) else None
            new = self.name(n, prev, b.alias.get(child, child))
            if not new:
                pending.append(n)
                continue
            direct = new in b.edges.get(prev, ())
            # An exported wrapper can survive in the symbol table while
            # this particular caller now reaches its child directly.
            if (not direct and child in b.edges.get(prev, ()) and n in a.edges.get(path[i-1], ())
                    and child in a.edges[n] and (not a.frame[n] or child not in a.edges[path[i-1]])):
                pending.append(n)
                continue
            if pending:
                via = self.bridge(prev, new) if prev and not direct else ()
                if direct or via:
                    for old in pending:
                        self.mapping.add(("fold", prev, old, new))
                        mapped.append((None, old))
                    if via:
                        mapped.extend((helper, None) for helper in via)
                        self.mapping.add(("bridge", prev, " -> ".join(via), new))
                else:
                    gaps.extend(pending)
                pending.clear()
            elif prev and not direct and (n in a.edges.get(path[i-1], ()) or
                                          (a.indirect.get(path[i-1]) and not b.indirect.get(prev))):
                via = self.bridge(prev, new)
                if via:
                    mapped.extend((helper, None) for helper in via)
                    self.mapping.add(("bridge", prev, " -> ".join(via), new))
                else:
                    gaps.append(f"{prev} -> {new}")
            if n != new:
                self.mapping.add(("alias" if not n.startswith(OUTLINE) else "outline", prev or "", n, new))
            mapped.append((new, n))
        gaps.extend(pending)
        b.seeds[task].update(n for n, _ in mapped if n)
        delta = 0
        for i, (new, old) in enumerate(mapped):
            before = a.frame.get(old, 0)
            after = b.frame.get(new, 0)
            if after != before:
                changes.append(f"{new or old} {after-before:+d}")
            if restore and i+1 < len(mapped):
                successor, original = mapped[i+1]
                if (old, original) in self.restored:
                    before = 0
                    if new and successor and b.restored(new, successor):
                        after = 0
                    elif after:
                        changes.append(f"{new} live at tail +{after}")
            delta += after - before
        # A body can reach a higher peak just before releasing its frame.
        # Compare that peak as well as the deepest active frames.
        if restore and not gaps:
            actual = [n for n, _ in mapped if n]
            released = {(n, child) for (n, old), (child, nxt) in zip(mapped, mapped[1:])
                        if n and child and (old, nxt) in self.restored and b.restored(n, child)}
            if released or any(edge in self.restored for edge in zip(path, path[1:])):
                delta = replay.costs(b.frame, released)(actual) - replay.costs(a.frame, self.restored)(path)
        return Change(delta, tuple(changes), tuple(gaps))


def visitor(model):
    """Charge returning descendants, unwinding each sibling before the next.

    plugin.rs metadata_mask calls unique_members. json_value.rs enumerates
    distinct keys before invoking the inlined closure. Require both halves
    independently of what the parsed graph happens to contain.
    """
    nodes = {r["name"]: r for r in model.metadata["functions"]}
    required = {MASK: [VISITOR],
                VISITOR: [VALUE + "next_distinct", VALUE + "decoded", VALUE + "integer",
                          "xp_ffi::plugin::meta_key_hash_of"],
                VALUE + "next_distinct": [VALUE + "same_key", VALUE + "read_pair"],
                VALUE + "read_pair": [VALUE + "take_value"]}
    for caller, children in required.items():
        for child in children:
            require(caller in nodes and child in nodes and child in nodes[caller]["callees"]
                    and child in model.edges.get(caller, ()),
                    f"Missing visitor edge {caller} -> {child}")
    fatal = set(read(HERE / "data/metadata-bounds.json")["roots"])
    fatal.update(("__assert_func", "std::terminate()", "__stack_chk_fail",
                  "__wrap___cxa_throw", "__wrap___cxa_allocate_exception"))
    events = []

    @cache
    def returning(n):
        row = nodes[n]
        capsule = row["shared_capsule"]
        if capsule is not None:
            return capsule, (n,)
        children = []
        for child in row["callees"]:
            if child not in fatal:
                events.append(("call", n, child))
                children.append(returning(child))
                events.append(("return", n, child))
        peak, chain = max(children, default=(0, ()))
        return model.frame.get(n, row["frame"]) + peak, (n, *chain)

    size, path = returning(VISITOR)
    for n in required.keys() - {MASK}:
        require(any(parent == n for _, parent, _ in events), f"Unvisited {n}")
    return size, path, events


@dataclass(frozen=True)
class Row:
    task: str
    key: str
    default: int
    release: int
    limit: int
    diff: Change
    prefix: tuple = (0, 0)
    witness: str = ""

    @property
    def left(self):
        return STACK[self.task] - self.release - self.prefix[1]

    def fields(self):
        def verdict(spare):
            if spare < 0:
                return "over"
            return "gap" if self.diff.gaps else "within"

        return (self.task, self.key, self.left, verdict(self.left), self.release + self.prefix[1],
                STACK[self.task], STACK[self.task] - self.default - self.prefix[0],
                self.default, self.release, self.limit, self.limit - self.default,
                self.limit - self.release, verdict(self.limit - self.release),
                " | ".join(self.diff.changes), " | ".join(self.diff.gaps), self.witness)


HEADER = ("task", "key", "release_left", "physical", "release_used", "stack", "default_left",
          "default", "release", "ceiling", "default_spare", "release_spare", "ratchet",
          "changed_frames", "gaps", "witness")


def maximum(rows):
    """Keep independent maxima. A hole under either winner is still a hole."""
    best = max(rows, key=lambda r: r.release)
    gaps = tuple(dict.fromkeys(g for r in rows for g in r.diff.gaps))
    return replace(best, default=max(r.default for r in rows), diff=replace(best.diff, gaps=gaps))


def price(pair, task, key, total, limit, path, restore=False, extra=Change()):
    change = pair.walk(task, path, restore) + extra
    prefix = (0, 0)
    if path[0] == "loopTask(void*)":
        prefix = (pair.a.frame[WRAPPER], pair.b.frame[WRAPPER])
    elif path[0] == KEPT:
        # The inherited SD probes price only a suffix. Charge the largest
        # task-to-visitor prefix on the physical side, not on the old gate.
        owner, = (n for n in ("library", "files") if n + "-replay-sd-open" in key)
        caller = pair.kept[task, owner]
        prefix = caller.default, caller.release
        change += Change(gaps=caller.diff.gaps)
    elif path[0] != WRAPPER:
        change += Change(gaps=("task prefix before " + path[0],))
    return Row(task, key, total, total + change.delta, limit, change, prefix)


def continuation(pair, root, kind, mode="sleep"):
    first, second = (getattr(model, mode)["roots"][root][kind] for model in (pair.a, pair.b))
    delta = second["bytes"] - first["bytes"]
    if second["bytes"] < 0:
        return Change(gaps=(f"{root} {kind}",))
    return Change(delta, (f"{root} {kind} continuation {delta:+d}",) if delta else ())


def terminal(pair, chain, extra):
    """Keep any replay retry allowance. Replace the physical continuation
    only if it was charged in the default total. The root frame is in walk.
    """
    root = chain[-1]
    if not extra or root not in pair.a.sleep["roots"]:
        return Change()
    before = pair.a.sleep["roots"][root]["returning"]["bytes"] - pair.a.frame[root]
    if before < 0 or extra < before:
        return Change()
    if root not in pair.b.frame or root not in pair.b.sleep["roots"]:
        return Change(gaps=(root + " returning",))
    delta = pair.b.sleep["roots"][root]["returning"]["bytes"] - pair.b.frame[root] - before
    return Change(delta, (f"{root} returning suffix {delta:+d}",) if delta else ())


def replays(pair, data, mode, limits, transcript):
    """Every prefix × target gets its own charge, before any maxima or aliases."""
    groups = defaultdict(list)
    prefixes = []
    labels = {}
    tail_cost = {}
    kept = defaultdict(list)
    size = replay.costs(pair.a.frame, pair.restored)
    for index, row in enumerate(data["routes"]):
        task, path = row["task"], row["prefix"]
        require(path[0] == WRAPPER, f"Unexpected replay entry {path[0]}")
        start = pair.walk(task, path, True)
        targets = []
        for target, value in row["targets"].items():
            tail = value["tail"]
            chain = data["tails"][tail]["chain"]
            if mode == "stack" and KEPT in chain:
                head = path + chain[:chain.index(KEPT)]
                kept[task, target.removeprefix("kept list rows: ")].append(
                    price(pair, task, target, size(head), limits[task], head, True))
            if (task, tail) not in tail_cost:
                tail_cost[task, tail] = pair.walk(task, chain, True) + terminal(pair, chain, data["tails"][tail]["extra"])
            diff = start + tail_cost[task, tail]
            name = budgets.replay_route(row, target)
            label = name or "ordinary/" + target
            limit = (budgets.LOOP if task == "loop" else budgets.RENDER)[name] if name else limits[task]
            total = value["total"]
            result = Row(task, f"replay/{mode}/{label}", total, total + diff.delta, limit, diff,
                         witness=f"{mode}[{index}] {target}")
            transcript.writerow(result.fields())
            targets.append(result)
            groups[task, label].append(result)
            if name:
                labels[task + "/" + name] = result.key
        winner = maximum(targets)
        require(winner.default == row["total"], f"Wrong replay maximum at {index}")
        prefixes.append(winner)
        for lane, marker in popup_layer.LANES.items():
            if marker in path and popup_layer.layered(path):
                key = "popup/" + mode + "/" + lane
                groups[task, key].append(replace(winner, key=key, limit=limits[task]))
    peaks = [maximum(group) for group in groups.values()]
    pair.kept.update({key: maximum(values) for key, values in kept.items()})
    joined = {}
    for key, link in data["matched"].items():
        name = key.partition("/")[2]
        source = data["routes"][link["replay"]]
        row = maximum([prefixes[i] for i in link.get("ties", [link["replay"]])])
        limit = budgets.combined_limit(name, row.task, limits)
        if budgets.replay_alias(name, source):
            limit = prefixes[link["replay"]].limit
        item = replace(row, key=f"combined/{mode}/{key}", limit=limit)
        joined[key] = item
        if key.startswith(("inherited/", "sleep/")):
            peaks.append(item)
            if name in budgets.COMBINED:
                labels["combined/" + name] = item.key
    return peaks, joined, labels


def names(row):
    return [f["name"] for f in row["frames"]]


def screens(pair, selected):
    simple = pair.a.load("simple-screen-stack")["routes"]
    require(set("inherited/" + k for k, v in selected.items() if v["task"] in STACK) <= simple.keys(),
            "Missing inherited route")
    rows = {}
    for key, row in simple.items():
        task, chain = row["task"], row["chain"]
        limit = replay.LIMITS[task]
        extra = Change()
        if key.startswith("sleep/"):
            kind = key.rsplit("/", 1)[1]
            if kind != "entry":
                extra = continuation(pair, chain[-1], kind)
                chain = chain[:-1]
            if key[6:] in budgets.OVERRUN:
                limit = 8384
        rows[key] = price(pair, task, key, row["total"], limit, chain, bool(row.get("restored")), extra)
    baseline = read(HERE / "data/totals.json")
    for key, row in selected.items():
        if row["task"] == "excluded-render":
            rows[key] = price(pair, "render", key, row["total"], baseline["routes"][key] + 16, names(row))
    return rows


def protected(pair, summary, screens, joined):
    def inclusive(key):
        row = screens[key]
        return maximum([row, joined[key]]) if key in joined else row

    # report.py also pins these six paths separately from the task limits.
    keys = {
        "Dictionary forward": "d1-forward-b1-definition-parser-step-metric-0",
        "Dictionary recovery": "d1-recover-b1-definition-parser-step-metric-0",
        "Definition header": "o4b-definition-header-theme",
        "Bookmark header": "owned-list-header-bookmarks",
        "Keyboard truncation": "rust-keyboard-sdk-key-truncate-sd-open",
        "Keyboard measurement": "rust-keyboard-sdk-key-measure-sd-open",
    }
    rows = {name: inclusive("inherited/" + label) for name, label in keys.items()}
    rows["Cover + Custom fallback"] = screens["sleep/cover -> custom/source open/fatal"]
    get = read(pair.a.root / WORK / "file-get-bindings.json")["routes"]
    rows["File GET maximum"] = maximum([inclusive("inherited/" + key) for key in get])
    wifi = pair.a.load(str(WORK / "wifi-prefixes"))["routes"]
    old, new = (wifi_suffix.physical_bound(m.sleep)[0] for m in (pair.a, pair.b))
    for name, key, limit in wifi_suffix.ceilings(old, STACK["render"]):
        row = wifi[key]
        adjust = Change(new - old, (f"Wi-Fi suffix {new-old:+d}",) if new != old else ())
        rows[name] = price(pair, "render", name, row["total"] + old, limit, names(row), extra=adjust)
    name = "Sleep-entry plugin metadata fatal"
    emitter = pair.a.branches["emitter"]
    fatal = pair.a.metadata["roots"][MASK]["fatal"]["bytes"]
    rows[name] = price(pair, "loop", name, emitter["sum"] + fatal, 8192, names(emitter),
                       extra=continuation(pair, MASK, "fatal", "metadata"))
    require(rows.keys() == summary["protected"].keys(), "Unpaired protected limits")
    for name, row in rows.items():
        value, limit = summary["protected"][name]
        require(value == row.default, f"Protected total changed for {name}")
        limit += {"Keyboard truncation": 80, "Keyboard measurement": 208}.get(name, 0)
        yield replace(row, key="protected/" + name, limit=limit)


def auxiliary(pair, selected, directory):
    for name, branch in pair.a.branches.items():
        yield price(pair, "loop", "plugin/" + name, branch["sum"], 8192, names(branch))
    visits = []
    for model, side in ((pair.a, "default"), (pair.b, "release")):
        size, path, trace = visitor(model)
        branch = model.branches["sidecar fields"]
        require(names(branch)[-1] == VISITOR, "Missing visitor from sidecar fields")
        model.seeds["loop"].update(path)
        visits.append(branch["sum"] - model.frame[VISITOR] + size)
        (directory / (side + "-visitor.json")).write_text(json.dumps(dict(peak=path, events=trace), indent=2))
    delta = visits[1] - visits[0]
    yield Row("loop", "plugin/sidecar fields returning", *visits, 8192,
              Change(delta, (f"visitor {delta:+d}",) if delta else ()),
              (pair.a.frame[WRAPPER], pair.b.frame[WRAPPER]))

    for i, row in enumerate(pair.a.load("xtc-chapters")["routes"]):
        task = row["task"]
        yield price(pair, task, f"xtc-chapters/{row['name']}/{i}", row["total"],
                    replay.LIMITS[task] - budgets.RESERVE, row["chain"], True)
    for label, route in read(pair.a.root / WORK / "web-session.json")["routes"].items():
        task = "render" if route["path"][0] == "xp_app_render" else "loop"
        source = "mode-painted-text-0" if task == "render" else "web-move-xp_clippings_p17_p18_move_book"
        chain = names(selected[source])
        prefix = []
        for n in chain:
            if sum(pair.a.frame[p] for p in prefix) == route["prefix"]:
                break
            prefix.append(n)
        require(sum(pair.a.frame[p] for p in prefix) == route["prefix"], "Web prefix drift")
        yield price(pair, task, "web/" + label, route["total"], replay.LIMITS[task],
                    prefix + route["path"])
    gray = read(pair.a.root / WORK / "gray-plan-routes.json")
    execute = gray["links"][0]["caller"]
    helpers = [edge["callee"]["name"] for edge in gray["links"][:3]]
    for name in ("prepare", "admission", "replay"):
        route = gray[name]
        prefix = names(selected[route.get("prefix", gray["prepare"]["prefix"])])
        path = prefix[:prefix.index(execute)+1]
        if name == "prepare":
            shared = names(selected[gray["shared"]["route"]])
            render = gray["links"][3]["callee"]["name"]
            path += helpers + shared[shared.index(render):]
        else:
            path += (helpers[:1] if name == "admission" else []) + route["path"]
        yield price(pair, "render", "gray/" + name, route["total"], 5856, path)


def inventory(pair, directory):
    summary = pair.a.load("summary")
    require(not summary["failures"], "Default gate did not pass")
    return inventory_rows(pair, directory, summary)


def inventory_rows(pair, directory, summary):
    """Enumerate all measured rows, including those with ratchet findings."""
    selected = pair.a.load(str(WORK / "selected-production-chains"))["routes"]
    require(len(selected) == summary["routes"], "Incomplete selected routes")
    rows = []
    missing = []
    with (directory / "witnesses.tsv").open("w") as stream:
        writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
        writer.writerow(HEADER)
        for mode, limits in (("stack", budgets.ALL), ("resident", budgets.IN_MEMORY)):
            data = pair.a.load("replay-" + mode)
            if mode == "stack":
                pair.restored = set(map(tuple, data["restored"]))
                for binding in data["bindings"]:
                    for pc in binding["pcs"]:
                        pair.sources[binding["caller"], pc].add(binding["source"] + " -> " + binding["target"])
            peaks, joined, labels = replays(pair, data, mode, limits, writer)
            rows.extend(peaks)
            if mode == "stack":
                keys = {row.key: row for row in peaks}
                for name, pin in summary["replay_ceilings"].items():
                    if name not in labels:
                        missing.append(name)
                        continue
                    row = keys[labels[name]]
                    require((row.default, row.limit) == (pin["total"], pin["ceiling"]),
                            f"Named replay drift {name}")
                    if row.diff.gaps:
                        missing.append(name)
                screen = screens(pair, selected)
                require(sum(k.startswith("sleep/") for k in screen) == summary["continuations"],
                        "Missing sleep continuation")
                rows.extend(screen.values())
                rows.extend(protected(pair, summary, screen, joined))
                rows.extend(auxiliary(pair, selected, directory))
            for key, row in pair.a.load("text-paint-" + mode)["routes"].items():
                task = row["task"]
                limit = budgets.KEYBOARD.get(key.removeprefix("inherited/"), limits[task])
                rows.append(price(pair, task, f"text/{mode}/{key}", row["total"], limit, row["chain"], True,
                                  terminal(pair, row["chain"], row["terminal_extra"])))
    missing.extend(row.key for row in rows if row.diff.gaps and row.key.startswith("protected/"))
    return sorted(rows, key=lambda row: (row.left, row.task, row.key)), missing


def write_table(path, header, rows):
    with path.open("w") as stream:
        writer = csv.writer(stream, delimiter="\t", lineterminator="\n")
        writer.writerow(header)
        writer.writerows(rows)


def linked_inventory(pair, directory):
    """The release audit can abort while rebinding. Track its last recorded
    names separately from the projections, never count those names as proof.
    """
    def index(model):
        path = model.root / WORK / "routes-rebound.json"
        return {name: row["task"].removeprefix("excluded-")
                for name, row in read(path)["routes"].items()}

    a, b = index(pair.a), index(pair.b)
    changed = [(name, a.get(name, ""), b.get(name, ""))
               for name in sorted(a.keys() | b.keys()) if a.get(name) != b.get(name)]
    write_table(directory / "one-sided.tsv", ("key", "default_task", "release_task"), changed)
    return {task: dict(both=sum(a[k] == b[k] == task for k in a.keys() & b.keys()),
                       default_only=sum(t == task and k not in b for k, t in a.items()),
                       release_only=sum(t == task and k not in a for k, t in b.items()),
                       different_task=sum(a[k] == task != b[k] for k in a.keys() & b.keys()))
            for task in STACK}


def report(pair, directory):
    rows, missing = inventory(pair, directory)
    write_table(directory / "physical.tsv", HEADER, (row.fields() for row in rows))
    write_table(directory / "least-spare.tsv", HEADER,
                (r.fields() for r in sorted(rows, key=lambda r: r.limit - r.release)[:10]))
    write_table(directory / "mapping.tsv", ("kind", "caller", "body", "target"), sorted(pair.mapping))
    write_table(directory / "attention.tsv", HEADER,
                (r.fields() for r in rows if r.release > r.default or r.limit - r.release < 64))
    write_table(directory / "excess.tsv", HEADER,
                (r.fields() for r in sorted(rows, key=lambda r: r.diff.changes) if r.release > r.limit))
    sites = []
    coverage = {}
    rebound = linked_inventory(pair, directory)
    for task in STACK:
        subset = [r for r in rows if r.task == task]
        write_table(directory / (task + ".tsv"), HEADER, (r.fields() for r in subset))
        counts = Counter("gap" if r.diff.gaps else "paired" for r in subset)
        counts["above_ceiling"] = sum(r.release > r.limit for r in subset)
        counts["above_stack"] = sum(r.left < 0 for r in subset)
        for profile, model in (("default", pair.a), ("release", pair.b)):
            pcs = list(model.sites(task))
            counts[profile + "_indirect"] = len(pcs)
            for pc, op, caller in pcs:
                source = pair.sources.get((caller, pc), ()) if profile == "default" else ()
                sites.append((profile, task, pc, op, caller, " | ".join(sorted(source))))
        coverage[task] = counts
        print(task, dict(counts))
    write_table(directory / "indirect.tsv", ("image", "task", "pc", "op", "caller", "default_binding"), sites)
    complete = (pair.b.root / "summary.json").exists()
    failures = pair.b.load("summary")["failures"] if complete else None
    result = dict(default=pair.a.image.digest, release=pair.b.image.digest, coverage=coverage,
                  rebound_inventory=rebound, release_summary_available=complete,
                  release_gate_failures=failures, missing_or_partial=missing)
    (directory / "coverage.json").write_text(json.dumps(result, indent=2) + "\n")
    print(len(rows), "routes,", len(missing), "unconfirmed names")
    unmatched = any(v["default_only"] or v["release_only"] or v["different_task"] for v in rebound.values())
    bad = any(r.left < 0 or r.release > r.limit or r.diff.gaps for r in rows)
    return int(not complete or bool(failures) or bool(missing) or unmatched or bad)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--tool-prefix", default="riscv32-esp-elf-")
    for role in ("default", "release"):
        parser.add_argument("--" + role, required=True, type=Path)
        parser.add_argument("--" + role + "-audit", type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    models = [Model(prepare(getattr(args, role), args.out, getattr(args, role + "_audit"),
                            args.tool_prefix, role)) for role in ("default", "release")]
    return report(Pair(*models), args.out)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as exc:
        print(f"Cannot pair images. {exc}", file=sys.stderr)
        sys.exit(2)
