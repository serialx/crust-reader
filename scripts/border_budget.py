"""Source identities and integration step budgets shared with the port inventory."""
from collections import Counter, defaultdict
import json
from pathlib import Path
import subprocess
from typing import NamedTuple

from check_rust_ports import contracts

LAYERS = Path("scripts/rust_ports/layers.json")
ALLOWANCES = "scripts/rust_ports/allowances/"
KINDS = ("unsafe", "exports", "imports", "raw_fields", "fn_fields", "extern_c_fns")


class Source(NamedTuple):
    digest: bytes
    sites: list
    crate: str
    shipping: bool


def git(*args):
    return subprocess.check_output(["git", *args], text=True)


def revision(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").strip()


def default_layers():
    return json.loads(Path(__file__).with_name("rust_ports").joinpath("layers.json").read_text())


def inputs(ref):
    """Only read data from the compared tree, never execute its scripts."""
    if ref:
        commit = revision(ref)
        names = git("ls-tree", "-r", "--name-only", commit, "scripts/rust_ports").splitlines()

        def read(name):
            return git("show", f"{commit}:{name}")
    else:
        names = git("ls-files", "-co", "--exclude-standard", "--", "scripts/rust_ports").splitlines()
        names = [p for p in names if Path(p).is_file()]

        def read(name):
            return Path(name).read_text()
    layers = json.loads(read(str(LAYERS))) if str(LAYERS) in names else default_layers()
    ports = contracts(read) if "scripts/rust_ports/ports.lock" in names else {}
    cards = {p: read(p) for p in names if p.startswith(ALLOWANCES)}
    return layers, ports, cards


def edges(rules):
    return {(src, dst) for src, deps in rules.items() for dst in deps}


def edge_errors(old, new, layers):
    forbidden = edges(layers["forbidden"])
    allowed = edges(layers["allowed"])
    for src, dst in sorted((allowed | edges(new)) & forbidden):
        yield f"{src}: forbidden dependency on {dst}"
    for src, dst in sorted(edges(new) - edges(old) - allowed):
        yield f"{src}: new dependency on {dst}"


def renames(before, after):
    """Transfer file-level exceptions only with an identical deleted file."""
    removed = defaultdict(list)
    for path in sorted(before.keys() - after.keys()):
        source = before[path]
        removed[source.digest, source.shipping].append(path)
    result = {}
    for path in sorted(after.keys() - before.keys()):
        source = after[path]
        if matches := removed[source.digest, source.shipping]:
            result[path] = matches.pop()
    return result


def inventory(files):
    counts = defaultdict(Counter)
    occurrences = defaultdict(Counter)
    for path, (_, sites, crate, shipping) in files.items():
        if not shipping and crate == "other":
            continue  # Independent host harnesses have their own reason gate.
        counts.setdefault(crate, Counter())  # Show safe crates too.
        for kind, label, digest in sites:
            counts[crate][kind] += 1
            counts["workspace"][kind] += 1
            if shipping:
                counts["production"][kind] += 1
            occurrences[shipping, kind, label, digest][path] += 1
    return counts, occurrences


def compare_sites(before, after):
    moves, additions = [], []
    for key, destinations in sorted(after.items()):
        _, kind, label, digest = key
        sources = before.get(key, Counter())
        # Cancel in place before pairing duplicates. Each deletion pays once.
        available = sorted((sources - destinations).elements())
        for path in sorted((destinations - sources).elements()):
            item = dict(counter=kind, item=label, id=digest, to=path)
            if available:
                moves.append({**item, "from": available.pop()})
            else:
                additions.append(item)
    return moves, additions


def allowances(old, new):
    used = Counter()
    entries = []
    for path, data in sorted(new.items()):
        if path in old:
            if old[path] != data:
                raise ValueError(f"{path}: do not edit a prior allowance")
            continue
        card = json.loads(data)
        if (not isinstance(card, dict) or set(card) != {"unit", "reason", "counter", "amount"}
                or not all(isinstance(card[k], str) and card[k].strip() for k in ("unit", "reason", "counter"))
                or type(card["amount"]) is not int or card["amount"] <= 0):
            raise ValueError(f"{path}: expected unit, counter, positive integer amount and reason")
        used[card["counter"]] += card["amount"]
        entries.append(card)
    if old.keys() - new.keys():
        raise ValueError("removed prior allowance")
    return used, entries


def evaluate(before, after, base, tip, *, action="check"):
    old, sources = inventory(before)
    new, destinations = inventory(after)
    moves, additions = compare_sites(sources, destinations)
    _, previous, prior = inputs(base)
    layers, current, cards = inputs(tip)
    errors = []
    if previous.keys() - current.keys():
        raise ValueError("missing port contracts")
    for key, items in current.items():
        old["workspace"][key] = len(previous.get(key, set()))
        new["workspace"][key] = len(items)
        for pair in sorted(items - previous.get(key, set())):
            additions.append(dict(counter=key, item=" ".join(pair), to="scripts/rust_ports"))
    used, entries = Counter(), []
    if action in ("step", "update"):
        if action == "update":
            # A lock may be prepared before commit, but only from staged cards.
            for path in cards.keys() - prior.keys():
                if git("show", ":" + path) != cards[path]:
                    raise ValueError(f"{path}: stage this allowance before updating")
        used, entries = allowances(prior, cards)
    for key, amount in used.items():
        delta = new["workspace"][key] - old["workspace"][key]
        if amount > delta:
            errors.append(f"{key}: allowance {amount} exceeds increase {delta}")
    remaining = used.copy()
    charged = Counter()
    for item in additions:
        key = item["counter"]
        if remaining[key]:
            remaining[key] -= 1
            if item["to"] in after:
                target = after[item["to"]]
                charged[target.crate, key] += 1
                if target.shipping:
                    charged["production", key] += 1
        else:
            errors.append(f"{item['to']}: new {key} {item['item']}")
    rows = table(old, new, moves, after, current, used, charged, layers)
    return dict(rows=rows, moves=moves, allowances=entries), errors, layers


def table(old, new, moves, after, current, used, charged, layers):
    rows = []
    moved = Counter()
    for item in moves:
        key = item["counter"]
        moved["workspace", key] += 1
        target = after[item["to"]]
        moved[target.crate, key] += 1
        if target.shipping:
            moved["production", key] += 1
    for crate in sorted(old.keys() | new.keys() | {"workspace"}):
        for key in (*KINDS, *(current if crate == "workspace" else ())):
            a, b = old[crate][key], new[crate][key]
            row = dict(crate=crate, counter=key, base=a, tip=b, difference=b - a,
                       moved=moved[crate, key], allowances=used[key] if crate == "workspace" else charged[crate, key])
            if crate not in ("workspace", "production") and key in layers["finish"]:
                row["finish"] = "allowed" if crate in layers["finish"][key] else "zero"
            rows.append(row)
    return rows


def display(result):
    print("crate counter base tip difference moved allowances finish")
    for row in result["rows"]:
        print(*row.values())
    for item in result["moves"]:
        print("move", item["counter"], item["item"], item["id"][:12], item["from"], "->", item["to"])
    for card in result["allowances"]:
        print("allowance", card["unit"], card["counter"], card["amount"], card["reason"])
