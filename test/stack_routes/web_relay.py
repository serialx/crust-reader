"""Check the relay sink while the upstream SDK still owns its receive block."""
import json
import re

import linked


def qualify(work, routes, functions, blocks, edge, post_binding):
    def one(prefix, *parts):
        matches = [name for name in functions if name.startswith(prefix) and all(p in name for p in parts)]
        assert len(matches) == 1, (prefix, parts, matches)
        return matches[0]

    def indirect(caller, target, owner):
        sites = [line for line in blocks[caller].splitlines() if re.search(r"\b(?:jalr|jr)\s+[ast][0-9]+\s*$", line)]
        assert sites, caller
        assert f"<{target}>" in blocks[owner], (owner, target)
        return dict(caller=caller, target=target, sites=sites, binding=owner)

    def slot(caller, index):
        target, = [name for name, row in functions.items()
                   if int(row["address"], 16) == table[index] and name.startswith("WebRelayBridge::")]
        assert "jalr" in blocks[caller]
        return target, dict(caller=caller, target=target, slot=index, address=hex(table[index]))

    handle = "CrossPointWebServer::handleRelay()"
    binding = post_binding(handle)
    dispatch = "CrossPointWebServer::RouteHandler::handle(WebServer&, http_method, String const&)"
    prefixes = []
    for label, route in routes.items():
        frames = route["frames"]
        for i, frame in enumerate(frames):
            if frame["name"] == dispatch:
                prefixes.append((sum(f["frame"] for f in frames[:i+1]), label))
    prefix, label = max(prefixes)
    services = "WebRelayBridge::services"
    assert f"<{services}>" in blocks[handle]
    symbol, = [line for line in (work / "symbols.txt").read_text().splitlines() if line.endswith(" " + services)]
    address, size = (int(v, 16) for v in symbol.split()[:2])
    assert size == 7 * 4
    table = linked._elf_words((work / "firmware.elf").read_bytes(), address, 7)
    relay = "xp_web_relay"
    push = "xp_ffi::web::rpc::relay_push"
    writer = one("<xp_ffi::web::rpc::RelaySink as ", ">::write")
    block = one("xp_core::web_wire::response::block::<xp_ffi::web::rpc::RelaySink>")
    request, tls_slot = slot(relay, 3)
    write, write_slot = slot(writer, 6)
    stream, = [n for n in functions if n.startswith("pluginhttp::requestStream(") and n.endswith("bool ()> const&)")]
    start = one("pluginhttp::requestStream(", "operator()() const")
    sdk = "freeink::SecureHttpClient::"
    invoke = "std::_Function_handler<bool (unsigned char const*, unsigned int), "
    chunk = one(invoke + "pluginhttp::requestStream", "_M_invoke")
    head = one("std::_Function_handler<bool (int,", "WebRelayBridge::", "_M_invoke")
    data = one(invoke + "WebRelayBridge::", "_M_invoke")
    emit = one(sdk + "emitBody(")
    send = one(sdk + "sendRequest(", "std::function")
    before = [binding["native"], handle, relay, request, stream, send, one(sdk + "sendRequestOnce(")]
    after = [writer, write, one("(anonymous namespace)::CrossPointHttpServer::_currentClientWrite("),
             "NetworkClient::write(unsigned char const*, unsigned int)", "lwip_send",
             "netconn_write_partly", "netconn_write_vectors_partly", "netconn_apimsg",
             "tcpip_send_msg_wait_sem", "lwip_netconn_do_write", "lwip_netconn_do_writemore"]
    indirect_edges = [tls_slot, write_slot, indirect(emit, chunk, stream),
                      indirect(start, head, request), indirect(chunk, data, request),
                      indirect(head, push, relay), indirect(data, push, relay),
                      indirect("tcpip_send_msg_wait_sem", "lwip_netconn_do_write", "netconn_write_vectors_partly")]
    bound = {(e["caller"], e["target"]): e for e in indirect_edges}
    proof = dict(prefix=prefix, route=label, post=binding, paths={})
    for framing, read in (("fixed", ["readFixed"]), ("until-close", ["readUntilClose"]),
                          ("chunked", ["readChunked", "readFixed"])):
        readers = [one(sdk + name + "(") for name in read]
        for part, callback in (("head", [start, head, push]), ("body", [data, push, block])):
            for leaf in ("tcp_write", "tcp_output"):
                path = before + readers + [emit, chunk] + callback + after + [leaf]
                edges = [bound.get((a, b)) or edge(a, b) for a, b in zip(path, path[1:])]
                total = prefix + sum(functions[n]["frame"] for n in path)
                assert total <= 8192 - 800, (total, path)
                proof["paths"][f"{framing}-{part}-{leaf}"] = dict(total=total, edges=edges, path=path)
    (work / "web-relay.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("Relay through TCP send:", max(p["total"] for p in proof["paths"].values()), "B")
