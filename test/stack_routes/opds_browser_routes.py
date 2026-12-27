"""New stack routes for the Rust OPDS book browser paths no recorded route covers.

The frozen inventory predates the Rust owner, so these chains start at 0 and
are charged as growth with the full reserve (screen_stack.py). Each chain is
the Rust prefix of one path, then the deepest tail below it:

- a recorded engine tail (HTTP engine, SecureHttpClient, SD writes) where the
  path enters the shared engine, so new routes use the same measured tails as
  the rebound native routes;
- otherwise the deepest chain of direct linked calls below the last Rust
  function. That search skips abort, panic and C++ unwind continuations; they
  end the task and the audit already charges them on the native routes.
"""

from files_rebind import DELIVER
import list_frame
from opds_browser_rebind import (APPEND, CHUNK, CLIENT, ENGINE, FEED, HTTP, OPDS, OWNER, SCREEN, SESSION, TRANSPORT,
                                 rust_vtable)

PREFIX = "opds-browser-"
SEND = ("httptransfer::(anonymous namespace)::send(void*, char const*, XpHttpBytes, XpHttpAttemptCallbacks const*, "
        "XpHttpResponseFacts*)")
BODY = "std::_Function_handler<bool (unsigned char const*, unsigned int), httptransfer::(anonymous namespace)::send("
COMMON = "xp_ffi::http_transfer::transfer::common_entry"
CATALOG = "xp_ffi::http_transfer::transfer::catalog_entry"
ENGINE_CHUNK = "xp_ffi::http_transfer::transfer::chunk"
CATALOG_CHUNK = "xp_ffi::http_transfer::transfer::catalog_chunk"
SHELL_TRANSFER = "xp_ffi::app::catalog::shell::transfer::"
PAINT = "xp_ffi::app::catalog::shell::paint::"
SKIP = ("abort", "esp_system_abort", "__assert_func", "__cxa_throw", "__cxa_rethrow", "__cxa_allocate_exception",
        "_Unwind_", "std::__throw_", "std::terminate", "core::panicking::", "core::option::unwrap_failed",
        "core::result::unwrap_failed", "core::slice::index::", "__rustc::", "alloc::alloc::handle_alloc_error",
        "alloc::raw_vec::handle_error", "alloc::raw_vec::capacity_overflow")


def add_opds_browser_routes(routes, one, bind, proof, functions, image, release=None):
    def frame(name):
        return functions.get(name, {}).get("frame") or 0

    def weight(chain):
        return sum(frame(n) for n in chain)

    memo = {}

    def deepest(name, active=(), paths=None):
        """Deepest chain of direct linked calls from name (inclusive)."""
        if paths is None:
            paths = memo
        if name in paths:
            return paths[name]
        best = []
        for edge in functions.get(name, {}).get("calls", []):
            callee = edge["name"]
            if callee == "indirect" or callee.startswith(SKIP) or callee in active or callee not in functions:
                continue
            chain = deepest(callee, active + (name,), paths)
            if weight(chain) > weight(best):
                best = chain
        paths[name] = [name, *best]
        return paths[name]

    def tails(select):
        """Recorded engine tails from ENGINE on, for routes whose caller matches."""
        found = []
        for label, route in routes.items():
            chain = route["segments"]
            if ENGINE in chain and select(chain, chain.index(ENGINE)):
                found.append((weight(chain[chain.index(ENGINE):]), label, chain[chain.index(ENGINE):]))
        assert found
        total, label, tail = max(found, key=lambda row: (row[0], row[1]))
        return list(tail), label

    def add(label, path, task, note):
        assert label.startswith(PREFIX) and label not in routes
        routes[label] = dict(task=task, segments=list(path), notes="OPDS browser " + note)

    sources = {}
    rust_form = lambda chain, i: chain[i - 1] == HTTP + "transfer" and chain[i + 1] == COMMON
    rust_feed = lambda chain, i: chain[i - 1] == HTTP + "transfer" and chain[i + 1] == CATALOG and FEED in chain
    rust_catalog = lambda chain, i: chain[i - 1] == HTTP + "transfer" and chain[i + 1] == CATALOG
    native_progress = "(anonymous namespace)::progress("
    native_download = lambda chain, i: (chain[i - 1].startswith("HttpDownloader::downloadToFile(")
                                        and chain[i + 1] == COMMON
                                        and not any(n.startswith(native_progress) for n in chain[i:]))

    # Keyboard and details results return through Services::deliver_result.
    other = routes["r2-native-parent-handler-0-tlsf_malloc"]["segments"]
    returned = other[:other.index(DELIVER) + 1] + [SESSION + "returned"]
    keyboard = returned + [SCREEN + "returned", OPDS + "passphrase_entered"]
    # download_book is inlined into the out-of-line details_returned.
    details = returned + [SCREEN + "returned", OPDS + "details_returned", OPDS + "run_download"]
    loop = routes["native-filebrowser-admission"]["segments"][:6]
    fetch = [*loop, SESSION + "input", OWNER + "route", OWNER + "apply", SCREEN + "activate", OPDS + "navigate",
             OPDS + "start", OPDS + "fetch"]

    # 1. LCP unlock: passphrase result -> request_unlock -> Http::post (acquire.rs).
    tail, sources["unlock"] = tails(rust_form)
    add(PREFIX + "unlock-post", keyboard + [OPDS + "request_unlock", HTTP + "post", HTTP + "transfer"] + tail, "loop",
        "LCP unlock POST from the passphrase keyboard")
    unwrap = deepest("xp_lcp_unwrap")
    add(PREFIX + "unlock-unwrap", keyboard + [OPDS + "request_unlock"] + unwrap, "loop",
        "LCP content key unwrap after the unlock POST")

    # 2. Book download: details result -> run_download -> transfer::run -> transfer::send -> engine (Kind::Download).
    run = SHELL_TRANSFER + "run::<xp_ffi::app::catalog::opds::Opds>"
    send = SHELL_TRANSFER + "send::<xp_ffi::app::catalog::opds::Opds>"
    download = details + [run, send]
    tail, sources["download"] = tails(native_download)
    add(PREFIX + "download", download + tail, "loop", "book download through the shell transfer::send")
    # The engine reports progress to Consumer.progress = progress::<S> (shell/transfer.rs:99).
    progress = SHELL_TRANSFER + "progress::<xp_ffi::app::catalog::opds::Opds>"
    bind(ENGINE_CHUNK, progress, "rust/crates/xp-ffi/src/app/catalog/shell/transfer.rs:99 progress: Some(progress::<S>)")
    pump = tail[:tail.index(ENGINE_CHUNK) + 1]
    paths = None
    if release:
        from release_proof import apply_paths, download_progress
        blocks, symbols = release
        site = download_progress(OWNER, progress, image, blocks, functions, symbols)
        # Only this synchronous pump runs with the download still live.
        # Keep its memo separate from normal input and search.
        apply = OWNER + "apply"
        paths = apply_paths(site["actions"], OWNER, deepest, weight)
        proof["release download progress"] = dict(site, suffix=[progress, OWNER + "route", *paths[apply]])
    add(PREFIX + "download-progress", download + pump + deepest(progress, paths=paths), "loop",
        "shell progress pump during a book download")

    # 3. Search keyboard: Session::returned -> Screen::search. The search
    # description GET sinks into Client::description's closure; the feed then
    # starts through Opds::start -> Opds::fetch.
    search = returned + [SCREEN + "search"]
    tail, sources["search-feed"] = tails(rust_feed)
    add(PREFIX + "search-feed", search + [OPDS + "start", OPDS + "fetch", HTTP + "transfer"] + tail, "loop",
        "feed fetch from the search keyboard")
    describe = CLIENT + "description::{closure#0}"
    shim = one("<" + describe + " as core::ops::function::FnOnce<(&[u8],)>>::call_once::{shim:vtable#0}")
    proof.setdefault("OPDS browser sink vtables", {})[describe] = rust_vtable(image, describe, shim, functions)
    bind(CHUNK, describe, "rust/crates/xp-ffi/src/http_transfer/opds.rs:58 (c.sink)(bytes), vtable +16")
    tail, sources["search-description"] = tails(rust_catalog)
    tail = tail[:tail.index(CHUNK) + 1]
    add(PREFIX + "search-description", search + [OPDS + "prepare_search", HTTP + "transfer"] + tail + deepest(describe), "loop",
        "OpenSearch description GET from the search keyboard")

    # 4. Implicit login: Opds::fetch -> Client::unauthorized -> Transport::hop.
    # hop calls SdkLeaves.send itself (opds.rs:456) with receive as the body
    # callback (opds.rs:409), which appends to the login Capture.
    hop = TRANSPORT + "hop"
    unauthorized = fetch + [CLIENT + "unauthorized", hop]
    bind(hop, SEND, "rust/crates/xp-ffi/src/http_transfer/opds.rs:456 (sdk.send)")
    receive = "xp_ffi::http_transfer::opds::receive"
    found = []
    for label, route in routes.items():
        chain = route["segments"]
        if SEND in chain:
            part = chain[chain.index(SEND):]
            body = [i for i, n in enumerate(part) if n.startswith(BODY)]
            if body:
                found.append((weight(part[:body[0] + 1]), label, part[:body[0] + 1]))
    _, sources["hop"], body = max(found, key=lambda row: (row[0], row[1]))
    bind(body[-1], receive, "src/network/HttpTransfer.cpp:64 callbacks->body = opds.rs:409 receive")
    add(PREFIX + "hop-body", unauthorized + body + [receive, *APPEND, "tlsf_malloc"], "loop",
        "implicit login hop response body")
    add(PREFIX + "hop", unauthorized[:-1] + deepest(hop), "loop", "implicit login hop request")

    # 5. Shell<Opds> render: Session::render -> paint::render's closure ->
    # the Rust list frame, which asks the resource function of the shell for each leaf.
    render = routes["native-filebrowser-build"]["segments"][:4] + [SESSION + "render"]
    bind(render[-2], render[-1], "rust/crates/xp-ffi/src/app/catalog/shell.rs impl Session for Shell<S>")
    paint = render + [one(PAINT + "render::<xp_ffi::app::catalog::opds::Opds>::{closure#")]
    leaf, _ = list_frame.SCREENS["Opds"]
    bind(list_frame.SCENE, leaf, "rust/crates/xp-ffi/src/ui_plan.rs (recorder.resource)")
    bands = [[*list_frame.RECORDING, *deepest(leaf)],
             deepest("<xp_ffi::app::scene::shown_list::Update>::progress"),
             deepest("<xp_ffi::app::scene::shown_list::Update>::finish")]
    add(PREFIX + "render", paint + max(bands, key=weight), "render", "Shell<Opds> render")

    proof["OPDS browser route tails"] = sources
    return sorted(label for label in routes if label.startswith(PREFIX))
