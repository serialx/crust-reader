"""Inspect the shipping web and Calibre session in the linked C3 image."""

import json
import re

import budgets
import linked

APP = "xp_ffi::app::"
SERVER = "xp_ffi::web::server::"
TRANSFER = APP + "transfer::"
OWNER = "<" + TRANSFER + "Transfer as " + APP + "Session>::"
RUN = "<" + TRANSFER + "Transfer>::run"
EFFECT = "<" + TRANSFER + "Run as xp_ui::network::{}::Effects>::call"
LOOP = "<xp_ffi::app::App>::activity_loop"
ENTER = "<xp_ffi::app::App as xp_ui::app::Services<xp_ffi::app::Owner>>::enter"
WIRE = "xp_core::web_wire::"
NETWORK = "xp_ffi::web::lwip::Network<" + SERVER + "routes::LoopClock>"
SESSION = "<" + WIRE + "session::Session<" + NETWORK + ">>::"
CONTEXT = "<" + SERVER + "Context>::"
DISPATCH = CONTEXT + "route"
ROWS = "XP_NETWORK_MODES_PHYSICAL::{lambda(void*)#2}::_FUN(XP_NETWORK_MODES_PHYSICAL)"


def transport(method):
    return SESSION + method + "::<" + SERVER + "Handlers>"


def service(mode):
    return [
        OWNER + "input",
        RUN,
        EFFECT.format(mode),
        "<" + TRANSFER + "Run>::pump",
        transport("pump"),
    ]


def addresses(block):
    return {int(s, 16) for s in re.findall(r"# (3c[0-9a-f]{6}) <", block)}


def table(image, blocks, functions, owner, slots):
    candidates = []
    for addr in addresses(blocks[owner]):
        words = linked._elf_words(image, addr, max(slots) + 1)
        if all(
            words[i] == int(functions[target]["address"], 16)
            for i, target in slots.items()
        ):
            candidates.append(addr)
    assert candidates, (owner, slots)
    return dict(addresses=list(map(hex, candidates)), slots=slots)


def rebind(work, spec, functions, blocks, att):
    image = (work / "firmware.elf").read_bytes()
    proof = {}

    def bind(caller, target, source, offset=None):
        sites = re.findall(r"^.*\b(?:jalr|jr)\s+(?!ra\b)\w+$", blocks[caller], re.M)
        assert sites, caller
        if offset is not None:
            assert re.search(
                rf"lw\s+(\w+),{offset}\(\w+\).*?\bjalr\s+\1\b", blocks[caller], re.S
            )
        att["edges"].append(
            dict(
                caller=caller,
                callee=target,
                source=source,
                kind="typed callback",
                mechanism=sites,
            )
        )

    proof["owner"] = table(
        image,
        blocks,
        functions,
        TRANSFER + "create",
        {
            i: OWNER + name
            for i, name in enumerate(("enter", "input", "render", "exit"), 4)
        },
    )
    bind(ENTER, OWNER + "enter", "app/transfer.rs, Transfer::enter", 16)
    bind(LOOP, OWNER + "input", "app/transfer.rs, Transfer::input", 20)
    book = SERVER + "book"
    proof["files"] = table(image, blocks, functions, DISPATCH, {7: book})
    bind("<xp_ffi::web::Request>::book", book, "web/server/mod.rs, FILES.book")
    dav = SERVER + "dav::operation"
    assert "<" + dav + ">" in blocks[CONTEXT + "dav_services"]
    bind("xp_dav_handle", dav, "web/server/dav.rs, Context::dav_services")
    complete = "<xp_ffi::app::network_modes::NativeHost as xp_ui::network::modes_owner::Host>::complete"
    assert "<XP_NETWORK_MODES_PHYSICAL+0x4>" in blocks[complete]
    proof["mode"] = table(image, blocks, functions, complete, {0: ROWS})
    bind(complete, ROWS, "app/network_modes.rs, NativeHost::complete")
    (delete,) = [
        n
        for n in functions
        if n.startswith("<xp_ffi::app::clippings::Store<")
        and n.endswith(">::delete_for_path")
    ]
    # Direct mode and Wi-Fi results leave only Legacy (#0) and SettingsSection (#1).
    # Verify the latter in pop before rebinding the original section routes.
    (receiver,) = [
        name
        for name in functions
        if "::with_result::receive::" in name and name.endswith("{closure#1}>")
    ]
    retired = receiver.removesuffix("{closure#1}>") + "{closure#3}>"
    pop = "<xp_ui::app::Application<xp_ffi::app::Owner>>::pop::<xp_ffi::app::App>"
    assert f"<{receiver}>" in blocks[pop]
    for entry in att["edges"]:
        if entry["callee"] == retired:
            entry["callee"] = receiver
    web = modes = 0
    for label, row in spec["routes"].items():
        chain = row["segments"]
        if retired in chain:
            chain[chain.index(retired)] = receiver
        if "WebServer::handleClient()" in chain:
            web += 1
            is_dav = label.startswith("webdav-")
            path = service("web") + [
                transport("http_pump"),
                transport("request"),
                DISPATCH,
                "xp_dav_handle" if is_dav else "xp_web_files",
            ]
            if "xp_clippings_p17_p18_delete_for_path" in chain:
                end = chain.index("xp_clippings_p17_p18_delete_for_path")
                path += (
                    [dav]
                    if is_dav
                    else [
                        "<xp_ffi::web::Request>::delete_item",
                        "<xp_ffi::web::Request>::book",
                        book,
                    ]
                )
                path += [SERVER + "storage::book", delete]
            else:
                end = chain.index("xp_clippings_p17_p18_move_book")
                path += [
                    "xp_ffi::web_jobs::dav::transfer"
                    if is_dav
                    else "<xp_ffi::web::Request>::move_file",
                    APP + "clippings_facade::move_web_book",
                ]
            chain[chain.index(LOOP) + 1 : end + 1] = path
        elif label == "mode-facts":
            assert chain[-2] == APP + "network_modes::facts" and chain[-1].startswith(
                "ActivityManager::begin("
            )
            chain.pop()
        elif label == "mode-result":
            chain[chain.index(complete) + 1 :] = [
                ROWS,
                "NetworkModeSelectionActivity::visibleRows() const",
                "listIconFor(UIIcon, int)",
            ]
        elif (
            label.startswith("mode-")
            and "CrossPointWebServerActivity::run(unsigned char, unsigned char)"
            in chain
        ):
            modes += 1
            i = chain.index(
                "CrossPointWebServerActivity::run(unsigned char, unsigned char)"
            )
            path = [
                ENTER,
                OWNER + "enter",
                RUN,
                EFFECT.format("web"),
                APP + "network_modes::select",
            ]
            if label.startswith("mode-allocation-1040"):
                path += [
                    "alloc::alloc::alloc_zeroed",
                    "__rustc::__rust_alloc_zeroed",
                    "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc",
                ]
                end = chain.index("heap_caps_malloc")
            elif label.startswith("mode-allocation-208"):
                path += [
                    "xp_mode_rows_create",
                    "operator new(unsigned int, std::nothrow_t const&)",
                ]
                end = chain.index("malloc")
            else:
                assert label == "mode-native-constructor"
                path += [
                    "xp_mode_rows_create",
                    "NetworkModeSelectionActivity::NetworkModeSelectionActivity(GfxRenderer&, MappedInputManager&)",
                    "pthread_mutex_init",
                ]
                end = len(chain)
            chain[i:end] = path
    assert (web, modes) == (46, 5), (web, modes)
    return proof


def qualify(work, routes, functions, blocks, edge):
    """Charge both owners, including suspended TLS reads and their synchronous output."""
    image = (work / "firmware.elf").read_bytes()
    sdk = SERVER + "sdk::"
    methods = SERVER + "transfers::"
    tx = WIRE + "session::Tx<" + NETWORK + ">"
    http = WIRE + "session::Http<" + NETWORK + ">"
    output = " as " + WIRE + "Output>::"
    write = "<" + http + output
    request = transport("request")
    client = "<" + http + " as " + SERVER + "Client>::"
    channel = "<" + SERVER + "Channel" + output
    relay = "xp_web_relay"
    file_io = SERVER + "io"
    proof = {"routes": {}, "tables": {}}
    bindings = {}

    def one(prefix, *parts):
        matches = [
            n
            for n in functions
            if n.startswith(prefix)
            and "::{closure#" not in n.removeprefix(prefix)
            and all(p in n for p in parts)
        ]
        assert len(matches) == 1, (prefix, parts, matches)
        return matches[0]

    def indirect(caller, target, witness, slot=None):
        sites = re.findall(r"^.*\b(?:jalr|jr)\s+(?!ra\b)\w+$", blocks[caller], re.M)
        assert sites, caller
        if slot is None:
            assert f"<{target}>" in blocks[witness], (witness, target)
        else:
            assert proof["tables"][witness]["slots"][slot] == target
        bindings[caller, target] = dict(
            caller=caller, target=target, sites=sites, witness=witness, slot=slot
        )

    def path(name, prefix, steps, limit=8192):
        edges = [bindings.get((a, b)) or edge(a, b) for a, b in zip(steps, steps[1:])]
        total = prefix + sum(functions[n]["frame"] for n in steps)
        budgets.check(name, 0, total, limit)
        proof["routes"][name] = dict(
            total=total, prefix=prefix, edges=edges, path=steps
        )

    def start(label, stop):
        prefix = 0
        for f in routes[label]["frames"]:
            if f["name"] == stop:
                return prefix
            prefix += f["frame"]
        raise AssertionError(stop)

    loop = start("web-move-xp_clippings_p17_p18_move_book", OWNER + "input")
    application = "<xp_ui::app::Application<xp_ffi::app::Owner>>::"
    drain = application + "drain::<xp_ffi::app::App>"
    pop = application + "pop::<xp_ffi::app::App>"
    deliver = ENTER.removesuffix("enter") + "deliver_result"
    returned = [drain, pop, pop + "::{closure#0}", deliver, OWNER + "returned"]
    render = start("mode-painted-text-0", "xp_app_render")
    guard = "<xp_ffi::app::abi::Resources>::popup_draw"
    fatal = ["<" + TRANSFER + "Transfer>::failure", guard]
    proof["tables"]["owner"] = table(
        image,
        blocks,
        functions,
        TRANSFER + "create",
        {6: OWNER + "render", 9: OWNER + "returned"},
    )
    indirect("xp_app_render", OWNER + "render", "owner", 6)
    assert re.search(r"lw\s+\w+,36\(\w+\)", blocks[deliver])
    indirect(deliver, OWNER + "returned", "owner", 9)
    draw = ["xp_app_render", OWNER + "render", TRANSFER + "paint::prepare"]
    path(
        "render-labels",
        render,
        draw
        + [
            TRANSFER + "paint::labels",
            one(
                APP
                + "text_fit::fit_label::<"
                + TRANSFER
                + "paint::fit::{closure#0}::{closure#0}"
            ),
        ],
        6656,
    )
    path(
        "render-bands",
        render,
        draw + ["xp_native_simple_band_prepare", one("recordTransfer(")],
        6656,
    )
    proof["tables"]["relay"] = table(
        image,
        blocks,
        functions,
        DISPATCH,
        {2: sdk + "suspend", 3: sdk + "relay_stream", 6: sdk + "write"},
    )
    proof["tables"]["http"] = table(
        image,
        blocks,
        functions,
        request,
        {
            3: write + "flush",
            4: write + "write",
            6: client + "suspend",
            7: client + "resume",
        },
    )
    proof["tables"]["files"] = table(image, blocks, functions, DISPATCH, {5: file_io})
    proof["tables"]["transfer"] = table(
        image,
        blocks,
        functions,
        CONTEXT + "upload",
        {5: methods + "cancel", 7: methods + "send_ws"},
    )
    indirect("xp_web_upload", methods + "cancel", "transfer", 5)
    transfer = "<xp_ffi::web::Transfer>::"
    indirect(transfer + "ws_send", methods + "send_ws", "transfer", 7)
    file = "<xp_ffi::web::Request>::file"
    for caller in (file, transfer + "remove_upload"):
        indirect(caller, file_io, "files", 5)
    indirect(relay, sdk + "relay_stream", "relay", 3)
    indirect(relay, sdk + "suspend", "relay", 2)
    for idx, method in [(6, "suspend"), (7, "resume")]:
        indirect(sdk + "suspend", client + method, "http", idx)
    push = "xp_ffi::web::rpc::relay_push"
    writer = one("<xp_ffi::web::rpc::RelaySink as ", ">::write")
    block = one(WIRE + "response::block::<xp_ffi::web::rpc::RelaySink>")
    indirect(writer, sdk + "write", "relay", 6)
    tls = "xp_web_relay_stream"
    (stream,) = [
        n
        for n in functions
        if n.startswith("pluginhttp::requestStreamAwake(")
        and n.endswith("bool ()> const&)")
    ]
    begin = one("pluginhttp::requestStreamAwake(", "operator()() const")
    secure = "freeink::SecureHttpClient::"
    invoke = "std::_Function_handler<bool (unsigned char const*, unsigned int), "
    chunk = one(invoke + "pluginhttp::requestStreamAwake", "_M_invoke")
    head = one("std::_Function_handler<bool (int,", "xp_web_relay_stream", "_M_invoke")
    data = one(invoke + "xp_web_relay_stream", "_M_invoke")
    emit = one(secure + "emitBody(")
    send = one(secure + "sendRequest(", "std::function")
    for a, b, source in [
        (emit, chunk, stream),
        (begin, head, tls),
        (chunk, data, tls),
        (head, push, relay),
        (data, push, relay),
        (
            "tcpip_send_msg_wait_sem",
            "lwip_netconn_do_write",
            "netconn_write_vectors_partly",
        ),
    ]:
        indirect(a, b, source)
    for idx, method in [(3, "flush"), (4, "write")]:
        indirect(channel + method, write + method, "http", idx)
    incoming = one(WIRE + "websocket::incoming::<", SERVER + "Handlers>")
    event = one("<" + SERVER + "Handlers as " + WIRE + "websocket::Events>::event::<")
    disconnect = one("<" + WIRE + "websocket::Client>::disconnect::<")
    parser = [
        one(WIRE + n + "::<", SERVER + "Handlers>")
        for n in ["head::parse", "multipart::parse", "multipart::stream"]
    ]
    upload = [
        one("<" + SERVER + "Handlers as " + WIRE + "Handler>::data"),
        CONTEXT + "upload",
        "xp_web_upload",
    ]
    abort = [
        transfer + "abort_ws",
        transfer + "remove_upload",
        file_io,
        CONTEXT + "file",
        "xp_web_sd_remove",
    ]
    # The slot is an initialized HalFile, which implements the Print byte-span overload.
    (symbol,) = [
        s
        for s in (work / "symbols.txt").read_text().splitlines()
        if s.endswith(" V vtable for HalFile")
    ]
    base = int(symbol.split()[0], 16)
    write_bytes = "HalFile::write(unsigned char const*, unsigned int)"
    assert linked._elf_words(image, base + 8 + 12, 1) == [
        int(functions[write_bytes]["address"], 16)
    ]
    assert re.search(r"lw\s+(\w+),12\(\w+\)\n[^\n]*jr\s+\1", blocks["xp_web_sd_write"])
    proof["tables"]["sd"] = dict(addresses=[hex(base + 8)], slots={3: write_bytes})
    indirect("xp_web_sd_write", write_bytes, "sd", 3)
    write_path = [
        file,
        file_io,
        CONTEXT + "file",
        "xp_web_sd_write",
        write_bytes,
        "FsBaseFile::write(void const*, unsigned int)",
    ]
    for mode in ("web", "calibre"):
        prefix = service(mode)
        http_path = prefix + [transport("http_pump"), request]
        ws = prefix + [transport("ws_pump")]
        delivery = [event, CONTEXT + "websocket", "xp_web_ws"]
        path(mode + "-ws-abort", loop, ws + [disconnect] + delivery + abort)
        path(mode + "-ws-failed-write", loop, ws + [incoming] + delivery + abort)
        path(
            mode + "-ws-reply",
            loop,
            ws + [incoming] + delivery + [transfer + "ws_send", methods + "send_ws"],
        )
        path(mode + "-http-abort", loop, http_path + parser + upload + abort[1:])
        for filesystem in ("FatFile", "ExFatFile"):
            suffix = write_path + [
                filesystem + "::write(void const*, unsigned int)",
                one("SdSpiCard::writeSector("),
            ]
            path(
                mode + "-http-" + filesystem,
                loop,
                http_path + parser + upload + [transfer + "flush"] + suffix,
            )
            path(mode + "-ws-" + filesystem, loop, ws + [incoming] + delivery + suffix)
        path(
            mode + "-http-cancel",
            loop,
            http_path
            + parser
            + upload
            + [methods + "cancel", "<xp_ffi::app::App>::poll_input"],
        )
        path(mode + "-request-oom", loop, http_path + [SERVER + "xp_web_memory_error"])
        startup = one("<xp_ui::network::" + mode + "::State>::start::<" + TRANSFER)
        call = EFFECT.format(mode)
        start_path = returned + [
            RUN,
            startup,
            call,
            "<" + TRANSFER + "Run>::start",
            "<" + SERVER + "routes::Server>::allocate",
            "heap_caps_malloc",
        ]
        path(mode + "-allocate", loop, start_path)
        path(
            mode + "-fatal",
            loop,
            [
                OWNER + "input",
                RUN,
                call if mode == "web" else call.replace("::call", "::publish"),
            ]
            + fatal,
        )
        relay_path = http_path + [DISPATCH, relay]
        path(
            mode + "-suspend",
            loop,
            relay_path
            + [sdk + "suspend", client + "suspend", transport("close_ws"), disconnect]
            + delivery
            + abort,
        )
        path(
            mode + "-resume",
            loop,
            relay_path
            + [
                sdk + "suspend",
                client + "resume",
                one("<" + NETWORK + " as ", ">::listen"),
            ],
        )
        before = relay_path + [
            sdk + "relay_stream",
            tls,
            stream,
            send,
            one(secure + "sendRequestOnce("),
        ]
        tcp = [
            "<" + tx + ">::send",
            "hal_web_send",
            "lwip_send",
            "netconn_write_partly",
            "netconn_write_vectors_partly",
            "netconn_apimsg",
            "tcpip_send_msg_wait_sem",
            "lwip_netconn_do_write",
            "lwip_netconn_do_writemore",
        ]
        for framing, read in (
            ("fixed", ["readFixed"]),
            ("until-close", ["readUntilClose"]),
            ("chunked", ["readChunked", "readFixed"]),
        ):
            readers = [one(secure + n + "(") for n in read]
            for part, callback in (
                ("head", [begin, head, push]),
                ("body", [data, push, block]),
            ):
                for method in ("flush", "write"):
                    output_path = [
                        channel + method,
                        write + method,
                        "<" + tx + output + method,
                    ]
                    if method == "write":
                        output_path.append("<" + tx + output + "flush")
                    for leaf in ("tcp_write", "tcp_output"):
                        path(
                            f"{mode}-relay-{framing}-{part}-{method}-{leaf}",
                            loop,
                            before
                            + readers
                            + [emit, chunk]
                            + callback
                            + [writer, sdk + "write"]
                            + output_path
                            + tcp
                            + [leaf],
                        )
    (work / "web-session.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("Web session:", max(r["total"] for r in proof["routes"].values()), "B")
