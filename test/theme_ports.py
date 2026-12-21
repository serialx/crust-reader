"""Inspect the theme reload graph with the same arguments as check_rust_ports.py.

Run python3 test/theme_ports.py --ssd1677-resident --build-dir PATH
and add --fbf-compare for the matching comparison objects and archive.
"""

import sys
from collections import defaultdict
from pathlib import Path
from unittest.mock import patch

RELOAD = "xp_settings_shell_theme_reload"
THEMES = ("_ZTV9BaseTheme", "_ZTV9LyraTheme", "_ZTV16Lyra3CoversTheme", "_ZTV16RoundedRaffTheme")


def reachable(graph, definitions, start):
    seen = set()
    pending = [start]
    while pending:
        node = pending.pop()
        if node in seen:
            continue
        seen.add(node)
        pending.extend(definitions.get(node, ()) if isinstance(node, str) else graph[node])
    return seen


def theme_matrix(native, exports, slots, expected):
    """Use the graph after analyse adds dispatch and Rust-filled edges."""
    graph, definitions, symbols, tables, _, _ = native
    # Cut only these relocations. Keep direct calls to the same methods,
    # other slots and any other data sharing the section.
    offsets = defaultdict(dict)
    for (_, name), (node, start, size) in symbols.items():
        if name not in THEMES or not size:
            continue
        for index in range(size // 4):
            if (name, index) in slots:
                offsets[node][start + 4 * index] = (name, index)

    remaining = graph.copy()
    methods = defaultdict(set)
    for node, positions in offsets.items():
        remaining[node] = set()
        for offset, target, kind in tables[node]:
            if offset in positions and kind == "R_RISCV_32":
                methods[positions[offset]].add(target)
            else:
                remaining[node].add(target)

    outside = reachable(remaining, definitions, RELOAD)
    if missing := slots - methods.keys():
        raise ValueError(f"missing theme slots: {sorted(missing)}")
    rows = {}
    for key, targets in sorted(methods.items()):
        if key[0] not in outside:
            raise ValueError(f"unreachable theme table: {key[0]}")
        rows[key] = set()
        for method in targets:
            rows[key].update(exports & reachable(graph, definitions, method))
        if not rows[key]:
            raise ValueError(f"cold theme slot: {key}")

    other = outside & exports
    union = other.union(*rows.values())
    if union != expected:
        raise ValueError(
            f"reload endpoints: missing {sorted(expected - union)}, extra {sorted(union - expected)}"
        )
    return rows, other


def last_slots(rows, other):
    """Cuts proceed from the highest slot down. Direct paths survive every cut."""
    last = {}
    for (_, index), endpoints in rows.items():
        for endpoint in endpoints:
            last[endpoint] = min(index, last.get(endpoint, index))
    return last | dict.fromkeys(other, "outside")


def main():
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
    import check_rust_ports as ports

    # Observe the real gate without changing its CLI, policy or verdict.
    with patch.object(ports, "analyse", wraps=ports.analyse) as analyse, \
            patch.object(ports, "compare", wraps=ports.compare) as compare:
        if ports.main() or not analyse.called:
            return 1
    native, rust, config, _ = analyse.call_args.args
    locks = ports.HERE / "rust_ports"
    slots = {
        (name, int(index))
        for name, index in map(str.split, (locks / "dynamic.lock").read_text().splitlines())
        if name in THEMES
    }
    expected = {
        target
        for root, target in map(str.split, (locks / "ports.lock").read_text().splitlines())
        if root == RELOAD
    }
    rows, other = theme_matrix(native, rust[0] | set(config["rustfill"]), slots, expected)
    from popup_ports import probe
    probe(ports, theme_matrix, analyse.call_args.args, compare.call_args.args, slots, expected, "--fbf-compare" in sys.argv)
    for (name, index), endpoints in rows.items():
        print(name, index, *sorted(endpoints))
    print("outside", *sorted(other))
    for endpoint, owner in sorted(last_slots(rows, other).items()):
        print("last", endpoint, owner)
    return 0


if __name__ == "__main__":
    sys.exit(main())
