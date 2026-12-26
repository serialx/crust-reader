"""Check the boundary between each linked Wi-Fi prefix and the fixed suffix."""

from linked import require


def check_entry(prefixes, definitions, calls):
    entries = {row["frames"][-1]["name"] for row in prefixes.values()}
    require(entries == {"xp_native_sd_file_open"}, f"Requalify Wi-Fi suffix entries: {sorted(entries)}")
    for entry in entries:
        targets = calls.get(entry, [])
        require(len(targets) == 2, f"{entry}: expected the font open and size calls, got {targets}")
        for target in targets:
            require(definitions.get(target), f"Wi-Fi suffix missing linked entry: {entry} -> {target}")
