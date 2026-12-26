"""Fault probes on the compiled popup paths. Use the same arguments as theme_ports.py."""

# RISC-V text section prefixes. Include data references, such as saved replay functions.
ROOTS = {
    "S": "Runtime.sleep_enter",
    "N": "xp_native_restore_navigation",
    "G": "xp_settings_shell_theme_reload",
    "Z": "xp_event_finished",
}
CAPTION = "_ZNK9BaseTheme13drawSubHeader"
SITES = {
    "G": (CAPTION,),
    "N": ("_Z20restorePopupUnderlay",),
    "S": ("_ZN12SleepNetwork4joinEb",),
    "Z": ("xp_event_finished",),
}


def probe(ports, theme_matrix, args, comparison, slots, expected):
    native, rust, config, headers = args
    graph, definitions, symbols, tables, functions, data = native
    exports = rust[0] | set(config["rustfill"])
    # Viewer delivery moved to Rust. Do not silently accept a returning native path.
    retired = ("capturePopup", "restorePopups", "submitPopup", "deliver")
    for _, section in graph:
        if section.startswith(".text._ZN20ListBandPresentation") and any(site in section for site in retired):
            raise ValueError(f"retired viewer popup path: {section}")

    # The last C3 popup slot has gone. Check both that cut and the remaining caption.
    if any("_ZNK9BaseTheme9drawPopup" in str(target) for rows in tables.values() for _, target, _ in rows):
        raise ValueError("native popup dispatch returned")
    name = "_ZTV9BaseTheme"
    altered = tables.copy()
    for (_, symbol), (node, start, size) in symbols.items():
        if symbol == name and size:
            offset, = [at for at, target, kind in tables[node]
                       if start <= at < start + size and kind == "R_RISCV_32" and target.startswith(CAPTION)]
            if (name, (offset - start) // 4) not in slots:
                raise ValueError("untracked caption slot")
            altered[node] = [row for row in tables[node] if row[0] != offset]
    try:
        theme_matrix((graph, definitions, symbols, altered, functions, data), exports, slots, expected)
    except ValueError as error:
        if "missing theme slots" not in str(error):
            raise
    else:
        raise AssertionError("missing caption slot accepted")

    # The real gate has already expanded dispatch. Repeat its traversal with distinct
    # exports so no two sites can hide behind a shared pair.
    changed = graph.copy()
    probes = {}
    for keys, sites in SITES.items():
        for site in sites:
            matches = [node for node in graph if node[1].startswith(".text." + site)]
            if len(matches) != 1:
                raise ValueError(f"{site}: expected one section, found {matches}")
            node, = matches
            target = "xp_probe" + site
            changed[node] = graph[node] | {target}
            probes[target] = {ROOTS[key] for key in keys}
    faults = (changed, definitions, symbols, tables, functions, data)
    paths, _, _ = ports.analyse(faults, (rust[0] | probes.keys(), rust[1]), config, headers)
    errors, _ = ports.compare(paths, *comparison[1:])
    rejected = {error.splitlines()[0] for error in errors}
    for target, roots in probes.items():
        found = {root for root, endpoint in paths if endpoint == target}
        if found != roots:
            raise ValueError(f"{target}: expected {sorted(roots)}, found {sorted(found)}")
        for root in roots:
            if f"new {root} -> {target}" not in rejected:
                raise AssertionError(f"accepted {root} -> {target}")
    print(f"Rejected missing caption slot and {len(probes)} fresh targets")
