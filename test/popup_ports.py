"""Fault probes on the compiled popup paths. Use the same arguments as theme_ports.py."""

# RISC-V text section prefixes. Include data references, such as saved replay functions.
ROOTS = {
    "S": "Runtime.sleep_enter",
    "N": "xp_native_restore_navigation",
    "G": "xp_settings_shell_theme_reload",
    "Z": "xp_mode_scene_error",
}
STYLE = "_ZNK9BaseTheme16batteryFillStyle"
SITES = {
    "G": (STYLE,),
    "N": ("_Z20restorePopupUnderlay",),
    "S": ("_ZN12SleepNetwork4joinEb",),
    "Z": ("xp_mode_scene_error",),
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

    # Cold selector slots still have a binding in H1. Returning a painter
    # or reaching an export from a selector must fail the ordinary gate.
    retired = ("9drawPopup", "13drawSubHeader", "15fillBatteryIcon")
    for (_, name), (node, start, size) in symbols.items():
        if "Theme" in name and name.startswith("_ZTV"):
            for offset, target, kind in tables[node]:
                if start <= offset < start + size and any(part in str(target) for part in retired):
                    raise ValueError(f"native theme painter returned: {target}")
    if slots:
        raise ValueError(f"unexpected hot theme slots: {slots}")
    try:
        theme_matrix(native, exports, {("_ZTV9BaseTheme", 5)}, expected)
    except ValueError as error:
        if "cold theme slot" not in str(error):
            raise
    else:
        raise AssertionError("cold style accepted as a hot slot")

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
    print(f"Rejected false hot slot and {len(probes)} fresh targets")
