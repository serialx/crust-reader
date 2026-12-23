"""Fault probes on the compiled popup paths. Use the same arguments as theme_ports.py."""

# RISC-V text section prefixes. Include data references, such as saved replay functions.
ROOTS = dict(zip("CSDIHJPRNATWG", (
    "EPUB.end_close", "Runtime.sleep_enter", "xp_native_dialog_begin", "xp_native_dictionary_publish",
    "xp_native_home_band_replay", "xp_native_join_network_handoff", "xp_native_popup_band",
    "xp_native_reader_source", "xp_native_restore_navigation", "xp_native_simple_band_prepare",
    "xp_native_toolbar_prepare", "xp_native_wifi_handoff",
    "xp_settings_shell_theme_reload",
)))
ROOTS.update(U="xp_native_home_restore_cover_underlay", Z="XP_PLUGIN_OUTBOX")
SITES = {
    "CDIHJPRATWG": ("_ZN20ListBandPresentation12recordPopups", "_ZN9BaseTheme11popupBounds",
                     "_ZN9BaseTheme10paintPopup", "_ZN9BaseTheme18paintPopupProgress"),
    "CDHJATW": ("_ZN20ListBandPresentation7deliver", "_ZN20ListBandPresentation13restorePopups",
                 "_ZN20ListBandPresentation11submitPopup"),
    "A": ("_ZZZN12_GLOBAL__N_110describeKoEPvRK11XpUiCommandR13SleepListLeaf",),
    "RT": ("_ZN12_GLOBAL__N_111ToolbarPlan6record", "_ZN12_GLOBAL__N_114ToolbarReceipt6replay"),
    # The EPUB reader records its labels in Rust. XTC, the dictionary and the viewer still use these.
    "IRT": ("_ZN24ReaderActionPresentation7prepare",),
    "IR": ("_ZN24ReaderActionPresentation6Active5popup", "_ZN24ReaderActionPresentation8Detached6pixels"),
    "PG": ("_ZN12_GLOBAL__N_115drawSourcePopup", "_Z21presentTransientPopup",
           "_ZN12_GLOBAL__N_117PopupPresentation8Snapshot7prepare"),
    "UPN": ("_Z20restorePopupUnderlay",),
    "S": ("_ZZN12SleepNetwork4joinEbENUlvE10_4_FUNEv",),
    "Z": ("_ZN12pluginevents12_GLOBAL__N_18Delivery9operation",),
}


def probe(ports, theme_matrix, args, comparison, slots, expected, fbf):
    native, rust, config, headers = args
    graph, definitions, symbols, tables, functions, data = native
    exports = rust[0] | set(config["rustfill"])
    # Suppress just one relocation, leaving the other three witnesses intact.
    name, index = "_ZTV9BaseTheme", 10
    altered = tables.copy()
    for (_, symbol), (node, start, size) in symbols.items():
        if symbol == name and size:
            altered[node] = [row for row in tables[node] if row[0] != start + 4 * index]
    try:
        theme_matrix((graph, definitions, symbols, altered, functions, data), exports, slots, expected)
    except ValueError as error:
        if "missing theme slots" not in str(error):
            raise
    else:
        raise AssertionError("missing popup slot accepted")

    # The real gate has already expanded dispatch. Repeat its traversal with distinct
    # exports so no two sites can hide behind a shared pair.
    changed = graph.copy()
    probes = {}
    for keys, sites in SITES.items():
        for site in sites:
            matches = [node for node in graph if node[1].startswith(".text." + site)
                       and ("describe" not in site or "KOReaderBands.cpp.o" in str(node[0]))]
            if len(matches) != 1:
                raise ValueError(f"{site}: expected one section, found {matches}")
            node, = matches
            target = "xp_probe" + site
            changed[node] = graph[node] | {target}
            probes[target] = {ROOTS[key] for key in keys if not (fbf and key in "JW")}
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
    print(f"Rejected missing popup slot and {len(probes)} fresh targets")
