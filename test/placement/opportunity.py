"""Read-only C3 placement screen. Prices are transfer bytes, not linked image deltas.

Inputs: a pair of profile directories with firmware.{elf,map}, PERF7 evidence
for the release ELF, and optionally the two unlinked Rust members PROFILE.o.
An object can corroborate a relaxation, never override the linked target.
"""
import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from c3_jump_layout import JAL_REACH, REACH_SLACK, check_reach, function_sizes, placement
from link_map import checked_map

PROFILES = ("default", "gh_release")
WINDOWS = ("W5", "W6", "W4")
SHORT = 2048


@dataclass(frozen=True)
class Section:
    start: int
    size: int
    name: str
    rust: bool


@dataclass(frozen=True)
class Edge:
    pc: int
    target: int
    width: int
    kind: str

    @property
    def branch(self):
        return self.pc + (4 if self.width == 8 else 0)


def sections(text):
    live = text.split("Linker script and memory map", 1)[1]
    body = re.search(r"^\.flash\.text\s+0x.*?(?=^\.|\Z)", live, re.M | re.S)[0]
    inputs = {}
    for name, addr, size, obj in re.findall(
        r"^ +(\.\S+)\s+(0x\w+) +(0x\w+) +([^\n]+)", body, re.M
    ):
        addr, size = int(addr, 16), int(size, 16)
        if size and ".o" in obj:
            if addr in inputs:
                raise ValueError("overlapping map inputs")
            inputs[addr] = Section(addr, size, name, "libxp_ffi.a(xp_ffi-" in obj)
    return inputs


def transfers(disassembly, counts):
    """Numeric no-alias disassembly. Never derive a distance from a symbol."""
    previous = None
    for row in disassembly.splitlines():
        if "\t" not in row:
            continue
        fields = row.split("\t")
        if len(fields) < 3 or not fields[0].endswith(":"):
            continue
        op = fields[2].strip()
        if op not in ("auipc", "jalr", "jal", "c.j", "c.jal"):
            if previous:
                counts["auipc_non_transfer"] += 1
                previous = None
            continue
        pc, word = int(fields[0][:-1], 16), int(fields[1], 16)
        # x5 is the alternate return address (outlined helpers and libgcc).
        rd = (word >> 7) & 31
        if previous:
            start, base, value = previous
            previous = None
            if (op == "jalr" and pc == start + 4 and base and
                    (word >> 15) & 31 == base and rd in (0, 1, 5)):
                low = (word >> 20) - ((word >> 31) << 12)
                target = (value + low) & 0xfffffffe
                yield Edge(start, target, 8, "call" if rd else "tail")
                continue
            counts["auipc_non_transfer"] += 1
        if op == "auipc":
            previous = pc, rd, pc + (word & 0xfffff000)
        elif op == "jalr":
            counts["unpaired_jalr"] += 1
        else:
            # objdump prints the numeric destination before any <alias+offset>.
            if op == "jal" and rd not in (0, 1, 5):
                continue
            address = fields[3].split()[0].split(",")[-1]
            call = rd != 0 if op == "jal" else op == "c.jal"
            yield Edge(pc, int(address, 16), 4 if op == "jal" else 2, "call" if call else "jump")


def relocation_sites(dump):
    section = None
    last = None
    for row in dump.splitlines():
        if row.startswith("RELOCATION RECORDS FOR ["):
            section = row.split("[")[1].split("]")[0]
            last = None
        elif section and section.startswith(".text.") and "R_RISCV_" in row:
            offset, kind, target = row.split()[:3]
            if kind in ("R_RISCV_CALL_PLT", "R_RISCV_CALL"):
                last = offset, target
            elif kind == "R_RISCV_RELAX" and last and last[0] == offset:
                yield section, int(offset, 16), last[1]
                last = None
            else:
                last = None


def corroborate(inputs, by_pc, sizes, sites, symbols):
    """Require the entire function's ordered CALL+RELAX transcript and size.

    Reverse each 8 -> 4 or 8 -> 2 contraction before matching the next
    offset. Data relocations, aliases at another PC and unmatched objects
    provide no evidence. A differing earlier relaxation can only lose proof.
    """
    names = Counter(s.name for s in inputs.values() if s.rust)
    confirmed = set()
    for s in inputs.values():
        if not s.rust or names[s.name] != 1 or s.name not in sites:
            continue
        delta = 0
        matched = []
        for offset, symbol in sites[s.name]:
            pc = s.start + offset - delta
            edge = by_pc.get(pc)
            if (not edge or pc + edge.width > s.start + s.size or
                    symbols.get(symbol) != {edge.target}):
                break
            matched.append(pc)
            delta += 8 - edge.width
        else:
            if sizes.get(s.name) == s.size + delta:
                confirmed.update(matched)
    return confirmed


def page_blocks(path, rows):
    stream = path.with_suffix(".txt.blocks").read_bytes()
    lengths = re.findall(rb"^B ([56]) (\d+)$", path.read_bytes(), re.M)
    if [key for key, _ in lengths] != [b"5", b"6"]:
        raise ValueError("expected ordered W5 and W6 recordings")
    offset = 0
    for key, length in lengths:
        window = "W" + key.decode()
        end = offset + int(length) * 8
        blocks = Counter(struct.iter_unpack("<II", stream[offset:end]))
        if sum(n * hits for (_, n), hits in blocks.items()) != rows[window]["raw"]:
            raise ValueError(f"{window} block count mismatch")
        yield window, blocks
        offset = end
    if offset != len(stream):
        raise ValueError("trailing or missing blocks")


def settings_blocks(lines, row):
    # R does not flush a slice in these recordings. Bound the straddler;
    # do not interpolate it or use the later paint-only .blocks stream.
    low, high = Counter(), Counter()
    previous = end = 0
    left = right = None
    released = False
    for line in lines:
        if line.startswith("S 4 "):
            previous, end = end, int(line.split()[2])
            if released and left is None:
                left = previous
                right = previous if previous == row["release"] else end
        elif line.startswith("R 4 "):
            if int(line.split()[2]) != row["release"]:
                raise ValueError("wrong W4 release")
            released = True
        elif line.startswith("M 4 2 "):
            if not released or int(line.split()[3]) != row["raw"] or end != row["raw"]:
                raise ValueError("wrong W4 endpoint")
            if left is None or not left <= row["release"] <= right:
                raise ValueError("missing W4 release slice")
            for blocks, start in ((low, right), (high, left)):
                if sum(n * hits for (_, n), hits in blocks.items()) != end - start:
                    raise ValueError("W4 slice count mismatch")
            return low, high
        elif released and line[0].isdigit() and end > row["release"]:
            pc, n, count = line.split()
            key = int(pc, 16), int(n)
            high[key] += int(count)
            if previous >= row["release"]:
                low[key] += int(count)
    raise ValueError("missing W4 display")


def branch_hits(blocks, base, code, branches):
    result = Counter()
    for (pc, n), hits in blocks.items():
        if not base <= pc < base + len(code):
            continue
        for _ in range(n):
            if pc in branches:
                result[pc] += hits
            pc += 4 if code[pc - base] & 3 == 3 else 2
    return result


def weights(evidence, revision, digest, base, code, edges):
    data = json.loads((evidence / f"{revision}-perf7.json").read_text())
    if data["elf"] != digest:
        raise ValueError("trace and release ELF differ")
    branches = {e.branch for e in edges} | {e.pc for e in edges if e.width == 8}
    result = []
    for attempt in (1, 2):
        rows = {w: data["rows"][w][attempt - 1] for w in WINDOWS}
        if any(r["marked"] for r in rows.values()):
            raise ValueError("marked recording")
        path = evidence / "pages" / f"{revision}-{attempt}" / "journey.txt"
        for _, blocks in page_blocks(path, rows):
            charged = branch_hits(blocks, base, code, branches)
            if any(charged[e.pc] != charged[e.branch] for e in edges if e.width == 8):
                raise ValueError("unequal page counts on halves of a pair")
            result.append(charged)
        path = evidence / "ui" / f"{revision}-settings{attempt}" / "journey.txt"
        with path.open() as f:
            for blocks in settings_blocks(f, rows["W4"]):
                result.append(branch_hits(blocks, base, code, branches))
        lo, hi = result[-2:]
        if any(lo[e.pc] > hi[e.branch] or lo[e.branch] > hi[e.pc]
               for e in edges if e.width == 8):
            raise ValueError("unequal W4 counts on halves of a pair")
    return result


def read_image(args, profile):
    elf = args.base / profile / "firmware.elf"
    text = checked_map(elf, prefix=args.prefix)
    inputs = sections(text)
    slack = check_reach(text)
    blob = elf.read_bytes()
    digest = hashlib.sha256(blob).hexdigest()

    def dump(*options):
        return subprocess.check_output([args.prefix + "objdump", *options], text=True)

    counts = Counter()
    disassembly = dump("-d", "-j", ".flash.text", "-M", "no-aliases,numeric", elf)
    edges = list(transfers(disassembly, counts))
    confirmed = set()
    if args.objects:
        obj = args.objects / (profile + args.suffix)
        sizes = function_sizes(dump("-h", obj))
        sites = defaultdict(list)
        for name, offset, target in relocation_sites(dump("-r", f"--stop-address={max(sizes.values())}", obj)):
            sites[name].append((offset, target))
        symbols = defaultdict(set)
        for line in subprocess.check_output([args.prefix + "nm", elf], text=True).splitlines():
            fields = line.split()
            if len(fields) == 3:
                symbols[fields[2]].add(int(fields[0], 16))
        confirmed = corroborate(inputs, {e.pc: e for e in edges}, sizes, sites, symbols)
        counts["corroborated"] = len(confirmed)
    hits = []
    if profile == "gh_release" and args.evidence:
        size, addr, offset = (int(v, 16) for v in re.search(
            r"\.flash.text\s+(\w+)\s+(\w+)\s+\w+\s+(\w+)", dump("-h", elf)
        ).groups())
        hits = weights(args.evidence, args.revision, digest, addr, blob[offset:offset + size], edges)
    return inputs, edges, confirmed, hits, slack, counts, digest


def transitions(before, after):
    # Match firmware_size.position_delta, including its repeated-target rule.
    counts = Counter()
    for caller in before.keys() & after.keys():
        old, new = before[caller].calls, after[caller].calls
        for key in old.keys() & new.keys():
            left, right = Counter(old[key]), Counter(new[key])
            for a, b in zip(sorted((left - right).elements()), sorted((right - left).elements())):
                counts[a, b, "jump" if key[1] else "call"] += 1
    return counts


def explain_join(base, join, prefix):
    import firmware_size as meter

    a = meter.inspect(base, prefix)
    b = meter.inspect(join, prefix)
    changes = transitions(a[1], b[1])
    delta = {k: b[0][k] - a[0][k] for k in ("fill", "framing")}
    delta["transfers"] = sum((y - x) * n for (x, y, _), n in changes.items())
    delta["position"] = sum(delta.values())
    if delta["position"] != meter.compare(a, b)["position"]:
        raise ValueError("position does not reconcile")
    delta["sites"] = {f"{kind} {x}->{y}": n for (x, y, kind), n in sorted(changes.items())}
    return delta


def reach_margin(edge):
    d = edge.target - edge.pc
    limit = SHORT if edge.width == 2 else JAL_REACH
    return min(d + limit, limit - 2 - d)


def new_width(edge, displacement):
    # Do not bank speculative extra compression or credit in-range long pairs.
    if edge.width == 8 and reach_margin(edge) >= 0:
        return 8
    if not -JAL_REACH <= displacement < JAL_REACH:
        return 8
    if edge.width == 2 and -SHORT <= displacement < SHORT:
        return 2
    return 4


class Layout:
    """Move whole input sections. Preserve order, gaps and all other code.

    Independent probes are first order: original widths for addresses. The
    common selection is re-priced jointly, including width feedback.
    """

    def __init__(self, inputs, edges, confirmed, hits):
        self.inputs = inputs
        self.hits = hits
        self.confirmed = confirmed
        self.anchor = min(s.start for s in inputs.values()
                          if s.rust and s.name.startswith(".text.OUTLINED_FUNCTION_"))
        self.cross = {}
        self.incident = defaultdict(set)
        self.fixed = Counter()
        starts = sorted(inputs)

        def owner(pc):
            index = bisect_right(starts, pc)
            if index:
                s = inputs[starts[index - 1]]
                if pc < s.start + s.size:
                    return s

        for e in edges:
            if e.width == 8 and reach_margin(e) >= 0:
                self.fixed["already_in_range"] += 1
                continue
            a, b = owner(e.pc), owner(e.target)
            if not a or not b:
                if e.width == 8:
                    self.fixed["outside_flash_inputs"] += 1
            elif a != b:
                self.cross[e.pc] = e, a, b
                self.incident[a.start].add(e.pc)
                self.incident[b.start].add(e.pc)
            elif e.width == 8:
                self.fixed["same_section"] += 1
        self.near = sorted((abs(reach_margin(e)), e.pc) for e, _, _ in self.cross.values())

    def probe(self, section, anchor):
        """Also check nonincident edges whose endpoints straddle a cut."""
        start, size = section.start, section.size
        destination = anchor - (size if start < anchor else 0)

        def shift(addr):
            if addr == start:
                return destination - start
            return size * ((addr >= anchor) - (addr > start))

        affected = self.incident[start].copy()
        for margin, pc in self.near:
            if margin > size:
                break
            affected.add(pc)
        changes = {}
        for pc in sorted(affected):
            e, a, b = self.cross[pc]
            width = new_width(e, e.target - pc + shift(b.start) - shift(a.start))
            if width != e.width:
                changes[pc] = width
        return changes

    def replay(self, selected, supported_only=False):
        """Insert selected sections before the outlined group, in input order."""
        order = sorted(self.inputs)
        group = [a for a in order if a in selected]
        # Leave every gap in the stream, even beside removed sections.
        # Insert the group without dragging padding from its old location.
        sequence = []
        for addr, end in zip(order, order[1:] + [order[-1] + self.inputs[order[-1]].size]):
            if addr == self.anchor:
                sequence.extend((a, 0) for a in group)
            gap = end - addr - self.inputs[addr].size
            sequence.append((None if addr in selected else addr, gap))
        changes = {}
        for _ in range(20):
            at = order[0]
            starts = {}
            shrinks = defaultdict(list)
            for pc, width in sorted(changes.items()):
                e, a, _ = self.cross[pc]
                shrinks[a.start].append((pc, e.width - width))
            for addr, gap in sequence:
                if addr is not None:
                    starts[addr] = at
                    at += self.inputs[addr].size - sum(x for _, x in shrinks.get(addr, ()))
                at += gap

            def place(pc, addr):
                return starts[addr] + pc - addr - sum(
                    n for site, n in shrinks.get(addr, ()) if site < pc)

            updated = {}
            for pc, (e, a, b) in self.cross.items():
                distance = place(e.target, b.start) - place(pc, a.start)
                width = new_width(e, distance)
                if supported_only and width < e.width and pc not in self.confirmed:
                    continue
                if width != e.width:
                    updated[pc] = width
            if changes == updated:
                return changes
            changes = updated
        raise ValueError("transfer widths did not converge")

    def price(self, changes):
        gains, losses, supported = 0, 0, 0
        work = [0] * len(self.hits)
        for pc, width in changes.items():
            e, _, _ = self.cross[pc]
            delta = e.width - width
            if delta > 0:
                gains += delta
                if pc in self.confirmed:
                    supported += delta
            else:
                losses -= delta
            for j, hits in enumerate(self.hits):
                # Only crossing the 8-byte boundary changes instruction count.
                sign = (e.width == 8) - (width == 8)
                if sign < 0 and j % 4 in (2, 3):
                    hits = self.hits[j ^ 1]  # subtract high for the lower bound
                work[j] += sign * hits[e.branch]
        return dict(gross=gains, lost=losses, net=gains - losses,
                    supported_net=supported - losses, instructions=work,
                    widths={hex(pc): width for pc, width in changes.items()})

    def selection(self, sites, probes, slack, supported_only):
        """One policy on all inputs. First long reference wins ties."""
        selected = set()
        room = slack - REACH_SLACK
        for site in sites.values():
            if site["owners"] != "RR" or not site["saved"]:
                continue
            addr = int(site["target"], 16)
            if addr not in self.inputs or addr in selected:
                continue
            section = self.inputs[addr]
            if section.name.startswith((".text.OUTLINED_FUNCTION_", ".text.xp_call_")):
                continue
            trial = probes[site["probe"]]
            if trial["supported_net" if supported_only else "net"] > 0 and section.size <= room:
                selected.add(addr)
                room -= section.size
        widths = self.replay(selected, supported_only)
        price = self.price(widths)
        moved = sum(self.inputs[addr].size for addr in selected)
        # Bound movement at either end, even if all contractions or
        # expansions landed on one side of the shared group.
        remaining = slack - moved - price["lost"] - price["gross"]
        if remaining < REACH_SLACK:
            raise ValueError("insufficient reach allowance")
        return dict(targets=[hex(a) for a in sorted(selected)], moved=moved,
                    remaining=remaining, **price)

    def inventory(self):
        probes = {}
        sites = {}
        for pc, (e, a, b) in self.cross.items():
            if e.width != 8:
                continue
            # Native moves are counterfactual diagnostics, not POS3 inputs.
            internal = a.rust and b.rust
            anchor = self.anchor if internal else a.start
            key = f"{b.start:x}@{anchor:x}"
            if key not in probes:
                probes[key] = self.price(self.probe(b, anchor))
            sites[hex(pc)] = dict(target=hex(e.target), kind=e.kind,
                                  owners=("R" if a.rust else "N") + ("R" if b.rust else "N"),
                                  relax=pc in self.confirmed, probe=key,
                                  saved=8 - probes[key]["widths"].get(hex(pc), 8),
                                  hits=[h[e.branch] for h in self.hits])
        return sites, probes


def candidates(model, names, sites, probes):
    # Only unique, named Rust targets, never aliases or compiler-numbered
    # outlined functions. Reject moves that cost bytes in short sites even
    # if they look profitable based on incoming long calls alone.
    result = {}
    freq = Counter(names.values())
    for site in sites.values():
        if site["owners"] != "RR" or not site["saved"]:
            continue
        target = int(site["target"], 16)
        name = names.get(target)
        if not name or freq[name] != 1 or target not in model.inputs:
            continue
        section = model.inputs[target]
        if section.name.startswith((".text.OUTLINED_FUNCTION_", ".text.xp_call_")):
            continue
        trial = probes[site["probe"]]
        if trial["net"] > 0 and trial["lost"] == 0:
            result[name] = target
    return result


def unique_names(elf, prefix):
    labels = defaultdict(set)
    for line in subprocess.check_output([prefix + "nm", "-nC", elf], text=True).splitlines():
        match = re.match(r"^([0-9a-f]+) [tTwW] (.+)$", line)
        if match:
            labels[int(match[1], 16)].add(match[2])
    return {a: next(iter(labels)) for a, labels in labels.items() if len(labels) == 1}


def analyze(args, tag, profile, image):
    inputs, edges, confirmed, hits, slack, counts, digest = image
    model = Layout(inputs, edges, confirmed, hits)
    sites, probes = model.inventory()
    names = unique_names(args.base / profile / "firmware.elf", args.prefix)
    choices = candidates(model, names, sites, probes)
    adaptive = model.selection(sites, probes, slack, False)
    supported = model.selection(sites, probes, slack, True)
    shorts = {}
    for pc, (e, _, _) in model.cross.items():
        if e.width != 8:
            shorts[hex(pc)] = dict(target=hex(e.target), kind=e.kind, width=e.width,
                                   hits=[h[e.branch] for h in hits])
    ledger = dict(sites=sites, probes=probes, shorts=shorts,
                  sections={hex(a): vars(s) for a, s in inputs.items()})
    (args.out / f"{tag}-{profile}.json").write_text(json.dumps(ledger, indent=1))
    internal = [s for s in sites.values() if s["owners"] == "RR"]
    summary = dict(elf=digest, counts=counts, fixed=model.fixed, slack=slack,
                   adaptive=adaptive, supported=supported,
                   sites=Counter(s["owners"] + "-" + s["kind"] for s in sites.values()),
                   internal_supported=sum(s["relax"] for s in internal),
                   internal_hits=[sum(s["hits"][i] for s in internal) for i in range(len(hits))],
                   independent=len(choices))
    return model, choices, summary


def common(models):
    # Intersect the *same* unambiguous targets, never sum independent trials.
    keys = sorted(set.intersection(*(set(choices) for _, choices, _ in models.values())))
    picked = []
    for key in keys:
        if all(sum(m.inputs[c[k]].size for k in picked + [key]) <= s["slack"] - REACH_SLACK
               for m, c, s in models.values()):
            picked.append(key)
    for m, c, summary in models.values():
        addresses = {c[k] for k in picked}
        summary["selection"] = {k: hex(c[k]) for k in picked}
        summary["moved_bytes"] = sum(m.inputs[a].size for a in addresses)
        summary["joint"] = m.price(m.replay(addresses))
    return {key: row for key, (_, _, row) in models.items()}


def check_order(inputs, objects, profile, prefix):
    """Replay just the host selector; never invoke the assembler or linker."""
    raw, ordered = (objects / (profile + suffix) for suffix in (".o", "-ordered.o"))
    objdump = prefix + "objdump"

    def names(path):
        return list(function_sizes(subprocess.check_output([objdump, "-h", path], text=True)))

    first = list(placement(objdump, raw))
    reserved = set(first)
    observed = names(ordered)
    expected = first + [n for n in observed if n.startswith(".text.xp_call_")]
    expected.extend(n for n in names(raw) if n not in reserved)
    live = [s.name for s in inputs.values() if s.rust]
    kept = set(live)
    if expected != observed or [n for n in expected if n in kept] != live:
        raise ValueError("fresh selection differs from the object or live map")
    return dict(before_stubs=len(first), ordered=len(expected), live=len(live))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("revision")
    parser.add_argument("out", type=Path)
    parser.add_argument("--prefix", default="riscv32-esp-elf-")
    parser.add_argument("--objects", type=Path, help="ordered Rust members PROFILE.o")
    parser.add_argument("--join", type=Path, help="compare a second pair of images using firmware_size")
    parser.add_argument("--join-objects", type=Path, help="raw PROFILE.o and PROFILE-ordered.o")
    args = parser.parse_args()
    args.suffix = ".o"
    args.out.mkdir(parents=True, exist_ok=True)
    models = {}
    for profile in PROFILES:
        models[f"base-{profile}"] = analyze(args, "base", profile, read_image(args, profile))
        if args.join:
            join = argparse.Namespace(**vars(args))
            join.base, join.objects, join.evidence = args.join, args.join_objects, None
            join.suffix = "-ordered.o"
            image = read_image(join, profile)
            key = f"join-{profile}"
            models[key] = analyze(join, "join", profile, image)
            summary = models[key][2]
            if join.objects:
                summary["refresh"] = check_order(image[0], join.objects, profile, args.prefix)
            elf = Path(profile) / "firmware.elf"
            summary["bridge"] = explain_join(args.base / elf, args.join / elf, args.prefix)
    result = common(models)
    output = dict(hit_order=["W5", "W6", "W4_low", "W4_high"] * 2, images=result)
    (args.out / "summary.json").write_text(json.dumps(output, indent=2) + "\n")
    for key, row in result.items():
        for policy in ("adaptive", "supported", "joint"):
            price = row[policy]
            print(key, policy, price["gross"], "-", price["lost"], "=", price["net"],
                  "B saved, instructions", price["instructions"])


if __name__ == "__main__":
    main()
