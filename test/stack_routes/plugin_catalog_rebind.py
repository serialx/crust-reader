"""Follow the retired native plugin catalog onto the Rust catalog owner.

PluginCatalogActivity, its CatalogUiActivity/CatalogActivity bases and
PluginHubInstallActivity are gone. The plugin catalog runs on the shared
catalog shell (app/catalog/plugins/binding/screen.rs). A book download
enters the same HTTP engine, so the engine and TLS tails stay as recorded.
"""

import json

from files_rebind import DELIVER
from linked import _elf_words

CATALOG = "xp_ffi::app::catalog::plugins::binding::screen::Catalog"
SHELL = "<xp_ffi::app::catalog::shell::Shell<" + CATALOG + ">"
SESSION = SHELL + " as xp_ffi::app::Session>::"
OWNER = SHELL + ">::"
SCREEN = "<" + CATALOG + ">::"
DEVICE = "<xp_ffi::app::catalog::plugins::binding::device::Device<" + CATALOG + ">"
INSTALL = DEVICE + " as xp_ffi::app::catalog::plugins::binding::Hal>::install_file"
TRANSFER = "xp_ffi::app::catalog::shell::transfer::"
RUN = TRANSFER + "run::<" + CATALOG + ">"
SEND = TRANSFER + "send::<" + CATALOG + ">"
PROGRESS = TRANSFER + "progress::<" + CATALOG + ">"
ENGINE = "xp_http_transfer_retire_n5_n6_c2_c4_b2"
CHUNK = "xp_ffi::http_transfer::transfer::chunk"
NATIVE_PROGRESS = "(anonymous namespace)::progress(void*, unsigned int, unsigned int)"
POLL_EDGES = "<xp_ffi::app::App>::poll_edges"
POLL = "(anonymous namespace)::appRuntime()::{lambda(unsigned char, unsigned char)#1}::_FUN(unsigned char, unsigned char)"
LEGACY_LOOP = "ActivityManager::begin(XpAppRuntime const&)::{lambda(void*)#3}::_FUN(void*)"
ADAPTER_LOOP = "RustActivityAdapter::loop()"
UPDATE = "MappedInputManager::update(bool) const"
SOURCE = "rust/crates/xp-ffi/src/app/catalog/shell.rs impl Session for Shell<S>"
NATIVE = ("PluginCatalogActivity::", "CatalogUiActivity::", "CatalogActivity::",
          "std::_Function_handler<void (unsigned int, unsigned int), CatalogActivity::",
          "std::_Function_handler<void (ActivityResult const&), CatalogActivity::")


def native(name):
    return name.startswith(NATIVE)


def progress_tail(rest):
    """Map what followed CatalogActivity::onDownloadProgress onto Shell::progress.

    The catalog and font pumps share App::poll_deferred. The loop calls
    the native poll leaf for GPIO and feedback only, then finishes in Rust.
    """
    if not rest:
        return []
    if rest == [ADAPTER_LOOP]:
        # onDownloadProgress ran the activity loop for touch input. The
        # shell reuses the published hit routing (shell.rs Shell::progress).
        return [OWNER + "route"]
    assert rest[0] == UPDATE, rest
    pump = ["<xp_ffi::app::App>::poll_deferred", POLL_EDGES]
    if rest[1:] == ["xp_app_event"]:
        # update() reported the poll to the app; the shell calls
        # App::input_polled itself.
        return [*pump, "<xp_ffi::app::App>::input_polled"]
    if rest[1] == "MappedInputManager::pollFinish() const":
        return [*pump, *rest[1:]]
    assert rest[1] in ("MappedInputManager::pollFeedback() const", "MappedInputManager::pollRaw() const"), rest
    return [*pump, POLL, *rest[1:]]


def rebind_plugin_catalog(routes, one, bind, proof, functions, work):
    if any(name.startswith("PluginCatalogActivity::") for name in functions):
        return  # The native catalog is still linked; its recorded routes apply.
    for name in (SESSION + "input", OWNER + "route", OWNER + "apply", SCREEN + "run", SCREEN + "download",
                 SCREEN + "readme", INSTALL, RUN, SEND, PROGRESS, POLL):
        assert name in functions, name

    loop = routes["native-filebrowser-admission"]["segments"][:6]
    assert loop[-1] == "<xp_ffi::app::App>::activity_loop"
    bind(loop[-1], SESSION + "input", SOURCE)
    # Screen::activate is inlined into Shell::apply. Catalog::run tail-jumps
    # to the selected branch (download or readme).
    activate = [*loop, SESSION + "input", OWNER + "route", OWNER + "apply", SCREEN + "run"]
    # download_row and book or bundle are inlined into Catalog::download;
    # Hal::install_file calls Shell::download (transfer::run), whose send
    # owns the request and calls the engine.
    download = [*activate, SCREEN + "download", INSTALL, RUN, SEND]
    # transfer.rs: Consumer.progress = progress::<S>; the engine's chunk
    # handler calls it where it called the native progress shim.
    bind(CHUNK, PROGRESS, "rust/crates/xp-ffi/src/app/catalog/shell/transfer.rs Consumer.progress")
    bind(DELIVER, SESSION + "returned", SOURCE)
    # Both progress owners now share poll_edges. Keep the recorded callback
    # identity and verify Runtime.input_poll in this image before using it.
    entry, = [s for s in (work / "symbols.txt").read_text().splitlines()
              if s.endswith(" (anonymous namespace)::appRuntime()::runtime")]
    slot = int(entry.split()[0], 16) + 4
    assert _elf_words((work / "firmware.elf").read_bytes(), slot, 1) == [int(functions[POLL]["address"], 16)]
    bind(POLL_EDGES, POLL, "rust/crates/xp-ffi/src/app/input_ports.rs App::poll_edges self.runtime.input_poll",
         via=PROGRESS)
    # Update routes receive their Rust Session prefix after catalog rebinding.

    files, readme, loops, retired = {}, {}, [], {}
    for label, route in routes.items():
        chain = route["segments"]
        if not any(native(n) for n in chain):
            continue
        if not any(n.startswith("PluginCatalogActivity::") for n in chain) and "CatalogUiActivity::loop()" in chain:
            # Loop routes that only passed through CatalogUiActivity::loop.
            i = chain.index("CatalogUiActivity::loop()")
            assert chain[i - 1] == LEGACY_LOOP and chain[i + 1] == ADAPTER_LOOP, label
            assert not any(native(n) for n in chain[i + 1:]), label
            chain.pop(i)
            loops.append(label)
            continue
        if label == "r2-native-parent-handler-5":
            # The native search keyboard result (CatalogActivity::launchSearch)
            # is gone. Shell::keyboard results return through deliver_result
            # and Session::returned, where Shell runs Screen::search.
            assert chain[-2].startswith("ActivityManager::begin(") and native(chain[-1]), chain
            other = routes["r2-native-parent-handler-0-tlsf_malloc"]["segments"]
            retired[label] = chain[chain.index("xp_keyboard_deliver"):]
            chain[:] = other[:other.index(DELIVER) + 1] + [SESSION + "returned"]
            continue
        if "xp_app_definition_open_native" in chain:
            # The README opens through Catalog::readme.
            i = chain.index("xp_app_definition_open_native")
            assert chain[i - 1] == "PluginCatalogActivity::activateIndex(int)", label
            chain[:] = [*activate, SCREEN + "readme", *chain[i:]]
            readme[label] = list(chain)
            continue
        assert label.startswith("http") and ENGINE in chain, label
        i = chain.index(ENGINE)
        before = list(chain)
        tail = chain[i:]
        assert tail[1] == "xp_ffi::http_transfer::transfer::common_entry", label
        if NATIVE_PROGRESS in tail:
            j = tail.index(NATIVE_PROGRESS)
            assert tail[j - 1] == CHUNK, label
            rest = tail[j + 1:]
            assert native(rest[0]), label  # the std::function invoker
            rest = rest[1:]
            if rest:
                assert rest[0] == "CatalogActivity::onDownloadProgress(unsigned int, unsigned int)", label
                rest = rest[1:]
            tail[j:] = [PROGRESS, *progress_tail(rest)]
        assert not any(native(n) for n in tail), label
        chain[:] = download + tail
        files[label] = dict(before=before, after=list(chain))
    assert len(files) == 111, len(files)
    assert len(readme) == 3, readme
    assert len(loops) == 117, len(loops)
    assert len(retired) == 1, retired
    for route in routes.values():
        assert not any(native(n) for n in route["segments"])
    proof["plugin catalog file GET"] = sorted(files)
    proof["plugin catalog README"] = sorted(readme)
    proof["plugin catalog loop step"] = loops
    proof["plugin catalog search result"] = retired
    # report.py protects the File GET maximum over these 111 routes.
    (work / "file-get-bindings.json").write_text(json.dumps(dict(proof={}, routes=files), indent=2) + "\n")
