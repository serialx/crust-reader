"""Follow the retired native OPDS book browser onto the Rust catalog owner.

The native browser (OpdsBookBrowserActivity, OpdsClient, OpdsHttpTransport)
is gone. Opds runs on the shared catalog shell. Every request still enters
the same HTTP engine, so the engine and TLS tails stay as recorded.
"""

import re
import struct
from pathlib import Path

from files_rebind import DELIVER

SHELL = "<xp_ffi::app::catalog::shell::Shell<xp_ffi::app::catalog::opds::Opds>"
SESSION = SHELL + " as xp_ffi::app::Session>::"
OWNER = SHELL + ">::"
OPDS = "<xp_ffi::app::catalog::opds::Opds>::"
SCREEN = "<xp_ffi::app::catalog::opds::Opds as xp_ffi::app::catalog::shell::Screen>::"
CLIENT = "<xp_core::opds::client::Client<xp_ffi::http_transfer::opds::Http>>::"
HTTP = "<xp_ffi::http_transfer::opds::Http>::"
TRANSPORT = "<xp_ffi::http_transfer::opds::Http as xp_core::opds::client::Transport>::"
ENGINE = "xp_http_transfer_retire_n5_n6_c2_c4_b2"
TRANSFER = "xp_ffi::http_transfer::transfer::"
NATIVE_SINK = "(anonymous namespace)::sink(void*, XpHttpBytes)"
CHUNK = "xp_ffi::http_transfer::opds::chunk"
FEED = CLIENT + "fetch_inner::{closure#0}"
CAPTURE = CLIENT + "capture::{closure#0}"
BEGIN = "<xp_core::opds::client::feed::Stream>::begin"
ATOM = ["<xp_core::opds::atom::Atom as xp_core::opds::Consumer>::write", "<xp_core::opds::atom::Atom>::parse"]
JSON = ["<xp_core::opds::json::FeedParser as xp_core::opds::Consumer>::write",
        "<xp_core::opds::json::sax::Sax>::write::<xp_core::opds::json::Catalog>"]
SOURCE = "rust/crates/xp-ffi/src/app/catalog/shell.rs:996 impl Session for Shell<S>"
NATIVE = ("OpdsBookBrowserActivity::", "freeink::opds::OpdsClient::", "OpdsHttpTransport::",
          "OpdsFeedParser::", "OpdsParser::", "Opds2Parser::")

# Growth of a Rust byte vector. finish_grow reallocates the existing block.
REALLOC = ["<alloc::raw_vec::RawVecInner>::finish_grow", "heap_caps_realloc", "heap_caps_realloc_base",
           "multi_heap_realloc", "multi_heap_realloc_impl", "tlsf_realloc"]
APPEND = ["<xp_core::opds::client::Capture>::append", "<alloc::vec::Vec<u8>>::try_reserve_exact",
          "<alloc::raw_vec::RawVecInner>::try_reserve_exact", *REALLOC]
MALLOC = ["heap_caps_malloc", "heap_caps_malloc_base", "heap_caps_aligned_alloc_base", "multi_heap_malloc",
          "multi_heap_malloc_impl", "tlsf_malloc"]
# Atom::parse appends each entry to the feed arena (atom.rs, Feed::push).
ARENA = ["<xp_core::opds::Feed>::push", "<xp_core::opds::Arena>::entry", "<xp_core::opds::Arena>::store",
         "<xp_core::opds::Arena>::reserve", "<alloc::raw_vec::RawVec<alloc::vec::Vec<u8>>>::grow_one",
         "<alloc::raw_vec::RawVecInner>::grow_amortized", *REALLOC, "tlsf_malloc"]


def native(chain):
    return any(name.startswith(NATIVE) or "freeink::opds::OpdsClient::" in name for name in chain)


def rust_vtable(image, closure, shim, functions):
    """Find the dyn FnMut(&[u8]) -> bool vtable: call_once shim at +12, call_mut at +16."""
    words = struct.pack("<II", int(functions[shim]["address"], 16), int(functions[closure]["address"], 16))
    phoff = struct.unpack_from("<I", image, 28)[0]
    size, count = struct.unpack_from("<HH", image, 42)
    found = []
    for index in range(count):
        kind, offset, address, _, length = struct.unpack_from("<5I", image, phoff + index * size)
        if kind != 1:
            continue
        at = image.find(words, offset, offset + length)
        while at >= 0:
            if (at - offset) % 4 == 0:
                found.append(address + at - offset - 12)
            at = image.find(words, at + 1, offset + length)
    assert found, closure
    return [hex(a) for a in found]


def rebind_opds_browser(routes, one, bind, proof, slot, functions, blocks, image, release_edge=None):
    if any(name.startswith("OpdsBookBrowserActivity::") for name in functions):
        return  # The native browser is still linked; its recorded routes apply.

    # Shell::route applies a driver delivery to the out-of-line
    # Screen::activate, which navigates or opens the details page.
    loop = routes["native-filebrowser-admission"]["segments"][:6]
    assert loop[-1] == "<xp_ffi::app::App>::activity_loop"
    bind(loop[-1], SESSION + "input", SOURCE)
    activate = [*loop, SESSION + "input", OWNER + "route", OWNER + "apply", SCREEN + "activate"]
    fetch = [*activate, OPDS + "navigate", OPDS + "start", OPDS + "fetch"]
    # Client::fetch with its authenticate GET and token form POST is inlined
    # into Opds::fetch. Opds::open_details calls the out-of-line
    # Opds::publication (Client::capture) and Opds::load_cover.
    details = [*activate, OPDS + "open_details"]
    entries = {
        "feed": fetch + [HTTP + "transfer"],
        "authenticate": fetch + [HTTP + "transfer"],
        "form": fetch + [HTTP + "transfer"],
        "publication": details + [OPDS + "publication", CLIENT + "capture", HTTP + "transfer"],
        "cover": details + [OPDS + "load_cover", HTTP + "transfer"],
    }
    # Http::transfer passes Kind::Catalog without a body or file. The engine
    # entry sends Catalog to catalog_entry and the rest to common_entry.
    expected = dict(feed="catalog_entry", authenticate="catalog_entry", publication="catalog_entry",
                    form="common_entry", cover="common_entry")

    # transfer.rs:578 calls Consumer.sink. Http::transfer sets it to
    # http_transfer::opds::chunk, which calls the borrowed dyn FnMut sink.
    catalog_chunk = TRANSFER + "catalog_chunk"
    bind(catalog_chunk, CHUNK, "rust/crates/xp-ffi/src/http_transfer/opds.rs:120-124 Consumer.sink = chunk")
    assert re.search(r"lw\s+(\w+),16\(\1\)\n[^\n]*jalr\s+\1$", blocks[CHUNK], re.M), blocks[CHUNK]
    tables = {}
    for closure in (FEED, CAPTURE):
        shim = one("<" + closure + " as core::ops::function::FnOnce<(&[u8],)>>::call_once::{shim:vtable#0}")
        tables[closure] = rust_vtable(image, closure, shim, functions)
        bind(CHUNK, closure, "rust/crates/xp-ffi/src/http_transfer/opds.rs:58 (c.sink)(bytes), vtable +16")
    proof["OPDS browser sink vtables"] = tables
    # feed.rs:46 selects the backend; both write methods are loaded by address.
    lines = blocks[FEED].splitlines()[1:]
    at = {line.split(":")[0].strip(): i for i, line in enumerate(lines)}
    sites = {}
    for parser in (ATOM[0], JSON[0]):
        i, register = next((i, m[1]) for i, line in enumerate(lines)
                           if (m := re.search(r"addi\s+(\w+),\1,-?\d+ # \w+ <" + re.escape(parser) + ">$", line)))
        # Follow at most one local jump to the shared call site.
        for line in lines[i + 1:i + 5]:
            if re.search(r"\bjalr\s+" + register + "$", line):
                break
            if (jump := re.search(r"\sj\s+([0-9a-f]+) <", line)):
                j = at[jump[1]]
                line = next(n for n in lines[j:j + 5] if re.search(r"\bjalr\s+" + register + "$", n))
                break
        else:
            raise AssertionError(parser)
        sites[parser] = [lines[i].strip(), line.strip()]
        bind(FEED, parser, "rust/crates/xp-core/src/opds/client/feed.rs:45 consumer().write")
    proof["OPDS feed backends"] = sites

    retired, rebound = {}, {}
    for label, route in routes.items():
        chain = route["segments"]
        if not native(chain):
            continue
        if label.startswith("r2-native-parent-handler-6"):
            continue
        assert label.startswith("http-") and ENGINE in chain, label
        i = chain.index(ENGINE)
        tail = chain[i:]
        if NATIVE_SINK in tail:
            j = tail.index(NATIVE_SINK)
            handler, rest = tail[j + 1], tail[j + 2:]
            assert "freeink::opds::OpdsClient::" in handler and handler not in functions, handler
            if "xp_ota_install" in chain[:i]:
                # HttpDownloader.cpp:25 has no OpdsClient std::function left
                # (data/dispatch.json lists no target). OTA keeps its own GET.
                retired[label] = tail[j + 1:]
                chain[i + j + 1:] = []
                continue
            assert tail[j - 1] == catalog_chunk, label
            if "::fetchFeed(" in handler:
                sink = [CHUNK, FEED]
                if not rest:
                    pass
                elif rest[-1] == "tlsf_malloc":
                    # selectBackend's allocation: the parser slot reservation
                    # in the out-of-line Stream::begin (feed.rs).
                    sink += [BEGIN, "<alloc::raw_vec::RawVecInner>::try_reserve_exact", "<alloc::raw_vec::RawVecInner>::finish_grow",
                             *MALLOC]
                elif rest == ["OpdsFeedParser::write(unsigned char const*, unsigned int)"]:
                    # Backend construction: Stream::begin allocates the feed
                    # and builds the parser in its slot.
                    sink.append(BEGIN)
                elif rest[-1].startswith("OpdsParser::write("):
                    sink += ATOM
                elif rest[-1].startswith("Opds2Parser::write("):
                    sink += JSON
                else:
                    # Expat's buffer and constructor failure logs. The Rust
                    # XML parser does not log; charge its arena growth.
                    assert any(n.startswith("logPrintf(") for n in rest), label
                    sink += ATOM + ARENA
                    retired[label] = rest
            else:
                assert "::authenticate(" in handler or "::fetchPublication(" in handler, handler
                sink = [CHUNK, CAPTURE]
                if rest and rest[-1] == "tlsf_malloc":
                    sink += APPEND + ["tlsf_malloc"]
                elif rest:
                    # std::string::append's length_error throw and its free.
                    # Capture::append reports a failed reservation instead.
                    assert rest[-1] == "tlsf_free" and "__cxa_throw" in rest, label
                    sink += APPEND + ["tlsf_free"]
                    retired[label] = rest
            tail[j - 1:] = [catalog_chunk, *sink]
        if "::loadDetailCover(" in "".join(chain[:i]):
            kind = "cover"
        elif "::fetchPublication(" in "".join(chain[:i]):
            kind = "publication"
        elif any(n.startswith("OpdsHttpTransport::postForm(") for n in chain[:i]):
            kind = "form"
        elif "::authenticate(" in "".join(chain[:i]):
            kind = "authenticate"
        else:
            assert any(n.startswith("freeink::opds::OpdsClient::fetchFeed(") for n in chain[:i]), label
            kind = "feed"
        assert tail[1] == TRANSFER + expected[kind], (label, tail[1])
        chain[:] = entries[kind] + tail
        rebound.setdefault(kind, []).append(label)
    assert {k: len(v) for k, v in rebound.items()} == dict(feed=47, authenticate=41, form=74, publication=41,
                                                          cover=48), {k: len(v) for k, v in rebound.items()}
    assert len(retired) == 18 + 4 + 2, len(retired)
    proof["OPDS browser requests"] = rebound
    proof["retired OPDS browser sink tails"] = retired

    # The passphrase keyboard returns through Services::deliver_result to
    # the shell. Screen::returned calls the out-of-line Opds::passphrase_entered.
    returned = SESSION + "returned"
    bind(DELIVER, returned, SOURCE)
    other = routes["r2-native-parent-handler-0-tlsf_malloc"]["segments"]
    base = other[:other.index(DELIVER) + 1] + [returned, SCREEN + "returned", OPDS + "passphrase_entered"]
    seen = []
    for label, route in routes.items():
        if not label.startswith("r2-native-parent-handler-6"):
            continue
        chain = route["segments"]
        assert any("OpdsBookBrowserActivity::promptLcpPassphrase(" in n for n in chain), label
        seen.append(label)
        path = list(base)
        if label.endswith("-tlsf_malloc"):
            # unlock_request reserves the request body (acquire.rs:471).
            path += [OPDS + "request_unlock", "<alloc::vec::Vec<u8>>::try_reserve",
                     "<alloc::raw_vec::RawVecInner>::try_reserve", "<alloc::raw_vec::RawVecInner>::grow_amortized",
                     *REALLOC, "tlsf_malloc"]
        elif label.endswith("-__ssprint_r"):
            # Charge the hash leaf before the hex loop. All fields through user_key
            # are function pointers. Verify its current position against the ELF.
            header = Path(__file__).resolve().parents[2] / "src/activities/browser/OpdsBrowserNative.h"
            fields = header.read_text().split("struct XpOpdsBrowser {", 1)[1].split("};", 1)[0]
            index = re.findall(r"\(\*(\w+)\)", fields).index("user_key")
            key = one("XP_OPDS_BROWSER::{lambda(unsigned char const*, unsigned int, unsigned char*)#")
            slot(path[-1], key, "XP_OPDS_BROWSER", index, "src/activities/browser/OpdsBrowserNative.cpp: XP_OPDS_BROWSER.user_key")
            proof.setdefault("retired OPDS passphrase printf", {})[label] = chain[chain.index("snprintf"):]
            if release_edge:
                from release_proof import opds_leaf
                proof["release OPDS leaf"] = opds_leaf(key, functions, release_edge)
                path += [key, "wc_Sha256Hash", "wc_Sha256Hash_ex.constprop.0"]
            else:
                path += [key, one("freeink::content::lcpUserKey(")]
        else:
            assert label == "r2-native-parent-handler-6", label
        chain[:] = path
    assert len(seen) == 3
    proof["OPDS passphrase results"] = seen
