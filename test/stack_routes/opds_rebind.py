"""Follow OPDS keyboard returns through Session and the two file writers."""

from files_rebind import DELIVER

DEVICE = "xp_ffi::app::catalog::device::"
OWNER = "<" + DEVICE + "Screen as xp_ffi::app::Session>::"
SCREEN = "<" + DEVICE + "Screen>::"
SOURCE = "rust/crates/xp-ffi/src/app/catalog/device.rs: impl Session for Screen"


def rebind_opds(routes, one, bind, proof, slot):
    returned = OWNER + "returned"
    bind(DELIVER, returned, SOURCE)
    editor = [returned, SCREEN + "edit"]
    folder = [returned, "xp_ffi::settings::save::save"]
    save = one("<xp_ffi::settings::opds::Store<", ">::save")
    failed = one("OpdsStorage::make()::{lambda(int, bool)", "::_FUN(")
    status = one("XP_SETTINGS_STORAGE::{lambda(void*, bool)", "::_FUN(")
    slot(editor[-1], failed, "XP_OPDS_STORAGE", 20, "src/OpdsServerStore.cpp: OpdsStorage.failed")
    slot(folder[-1], status, "XP_SETTINGS_STORAGE", 2, "src/CrossPointSettings.cpp: XP_SETTINGS_STORAGE.end")
    launch = "xp_ffi::app::keyboard::launch"
    required = launch + "_from"
    seen = []
    for label, route in routes.items():
        chain = route["segments"]
        if launch in chain:
            # Existing keyboard callers pass false to the shared native constructor.
            i = chain.index(launch) + 1
            bind(required, chain[i], "rust/crates/xp-ffi/src/app/keyboard.rs: launch_from")
            chain.insert(i, required)
        settings = any("OpdsSettingsActivity::" in name for name in chain)
        if not settings and not any("OpdsServerListActivity::" in name for name in chain):
            continue
        assert label.startswith("r2-native-parent-handler-")
        seen.append(label)
        # Same keyboard and result dispatch as Files, then a typed Session.
        other = routes["r2-native-parent-handler-0-tlsf_malloc"]["segments"]
        path = other[:other.index(DELIVER) + 1] + (editor if settings else folder)
        if "__ssprint_r" in label:
            log = next(i for i, name in enumerate(chain) if name.startswith("logPrintf("))
            path.extend([failed if settings else status, *chain[log:]])
        elif "tlsf_malloc" in label:
            if settings:
                path.append("<xp_ffi::app::resources::Text>::assign")
                path.extend(other[other.index("<xp_ffi::app::resources::Text>::assign_parts"):])
            else:
                # Folder normalization is fixed-size now. Charge the writer's
                # first-use settings mutex allocation instead.
                init = one("XP_SETTINGS_STORAGE::{lambda(void*, XpStoreSink*", "::_FUN(")
                slot(folder[-1], init, "XP_SETTINGS_STORAGE", 0, "src/CrossPointSettings.cpp: XP_SETTINGS_STORAGE.begin")
                path.extend([init, "PersistableStore<CrossPointSettings>::getInstance()", "pthread_mutex_init"])
                path.extend(chain[chain.index("malloc"):])
        elif settings:
            path.extend([save, "xp_store_rows_save"])
        chain[:] = path
    assert len(seen) == 24
    proof["OPDS result handlers"] = seen

    def add(label, path, task):
        assert label not in routes
        routes[label] = dict(task=task, segments=path, notes="OPDS " + label)

    render = routes["native-filebrowser-build"]["segments"][:4] + [OWNER + "render"]
    bind(render[-2], render[-1], SOURCE)
    build = render + [SCREEN + "build"]
    add("opds-list-populate", build + ["<" + DEVICE + "paint::Frame>::populate"], "render")
    add("opds-list-present", build + [SCREEN + "present"], "render")
    input_path = routes["native-filebrowser-admission"]["segments"][:6] + [OWNER + "input"]
    bind(input_path[-2], input_path[-1], SOURCE)
    add("opds-list-delete", input_path + [SCREEN + "activate", SCREEN + "edit", save, "xp_store_rows_save"], "loop")
    add("opds-list-reload", other[:other.index(DELIVER) + 1] + [returned, SCREEN + "reload", "xp_store_rows_load"], "loop")
    # The server editor uses the same constructor with from_opds set.
    for label, row in list(routes.items()):
        if label.startswith("o5a-keyboard-construction-"):
            chain = row["segments"]
            add(label.replace("o5a-", "opds-"), input_path + [SCREEN + "activate"]
                + chain[chain.index(required):], "loop")
