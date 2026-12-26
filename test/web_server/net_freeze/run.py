"""Compare the live physical calls and Rust RPC against NETD's ordered transcripts."""
import argparse
from itertools import zip_longest
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "test"))
from rust_host import cxx_command, rust_link_flags


def between(source, start, stop):
    at = source.index(start)
    return source[at:source.index(stop, at)]


def change(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f"expected one native site for {old}")
    return source.replace(old, new)


def physical():
    web = (ROOT / "src/network/WebPhysical.cpp").read_text()
    picker = (ROOT / "src/activities/network/WifiSelectionPhysical.cpp").read_text()
    out = [
        between(web, "XpWebText span(", "XpWebText view("),
        between(web, "struct CryptoBuffers", "CryptoBuffers& cryptBuffers("),
        between(web, "CryptoBuffers& cryptBuffers(", "\n"),
        between(web, "void* xp_web_crypto_new(", "\n"),
        between(web, "void xp_web_crypto_delete(", "\n"),
        between(web, "int32_t xp_web_decode(", "void xp_web_relay_prepare("),
        between(web, "void xp_web_crypto_init(", "void xp_web_fetch_prepare("),
        'extern "C" ' + between(web, "uint32_t xp_web_address(", "uint32_t xp_web_radio_mode("),
        between((ROOT / "src/MappedInputManager.cpp").read_text(), 'extern "C" bool xp_native_button_home(',
                'extern "C" bool xp_native_button_confirm('),
    ]
    # Keep the picker table's native lambdas, including both status branches.
    join = between(picker, "[](const char* ssid,", "},\n") + "}"
    status = between(picker, "[] {\n#ifdef CROSSPOINT_UI_ORACLE", "},\n") + "}"
    out.extend([f"const auto joinStation = {join};",
                f"const auto status = {status};", "#define CROSSPOINT_UI_ORACLE",
                f"const auto oracleStatus = {status};", "#undef CROSSPOINT_UI_ORACLE"])

    code = "\n".join(out)
    for name in ("new", "delete", "clear", "password", "encode", "output", "error"):
        code = change(code, "xp_web_crypto_" + name + "(", "native_" + name + "(")
    for name in ("bytes_new", "bytes_delete", "decode", "random", "hash", "encrypt", "decrypt", "generate", "private", "public", "sign", "extract"):
        code = change(code, "xp_web_" + name + "(", "native_" + name + "(")
    code = change(code, "void xp_web_crypto_init(", 'extern "C" void xp_web_crypto_init(')
    code = change(code, "makeUniqueNoThrow<Aes>()", "aesContext()")
    code = change(code, "return new (std::nothrow) CryptoBuffers;",
                  "return refuseContext ? nullptr : new (std::nothrow) CryptoBuffers;")
    for field in ("first", "second", "password", "encoded"):
        operation = f"swap(b.{field});" if field != "encoded" else "b.encoded = static_cast<const char*>(nullptr);"
        code = change(code, operation, operation + f' event("clear-{field}");')
    return code


def planted(source):
    setup = between(source, "WiFi.persistent(false);", "WiFi.disconnect(")
    source = change(source, setup, "WiFi.mode(WIFI_STA); WiFi.persistent(false); ")
    return source


def sampler(work, faulty):
    app = ROOT / "rust/crates/xp-ffi/src/app"
    buttons = (app / "buttons.rs").read_text()
    src = between(buttons, "pub(crate) fn back(", "pub(crate) fn sample(")
    web = (app / "web_services.rs").read_text()
    sample = between(web, "    buttons::back(home_action(), &mut *input)", "\n}")
    address = between((app.parent / "web.rs").read_text(), "// SAFETY: Samples", "// Web file-route policy")
    network = ROOT / "rust/crates/xp-ui/src/network"
    writer = between((network / "mod.rs").read_text(), "/// Write four decimal", "/// Catalog and Wi-Fi")
    station = between((app / "wifi.rs").read_text(), "    fn station_address(", "\n    }") + "\n    }"
    sample_ip = between((network / "wifi_owner/effects.rs").read_text(), "crate::network::ipv4(", ";")
    station += "\nfn picker(mut ip: [u8; 16]) -> [u8; 16] { " + sample_ip.replace("H::", "") + "; ip }"
    if faulty:
        held = between(src, "    if held", "    if edge")
        pressed = between(src, "    if edge", "    xp_native_button_home")
        src = change(src, held + pressed, pressed + held)
        address = change(address, "xp_web_address(false)", "xp_web_address(true)")
    model = (ROOT / "rust/crates/xp-ui/src/model.rs").read_text()
    fields = between(model, "#[repr(C)]", "pub const CONFIRM")
    code = r"""
#![no_std]
mod xp_ui { pub mod model { FIELDS } }
mod buttons {
    use super::xp_ui;
    KEYS
    unsafe extern "C" {
        safe fn xp_native_button_home(home: u8) -> bool;
        pub safe fn held(key: u8) -> bool;
        pub safe fn edge(key: u8, kind: u8, home: u8) -> bool;
    }
    SAMPLER
}
unsafe extern "C" {
    fn home_action() -> u8;
}
#[no_mangle]
pub unsafe extern "C" fn sample(input: *mut xp_ui::model::Input) -> bool { READ }
pub mod network { WRITER }
mod web { use crate as xp_ui; ADDRESS }
STATION
#[no_mangle]
pub extern "C" fn pickerIp(out: &mut [u8; 16]) { *out = picker(*out) }
#[no_mangle]
pub extern "C" fn webIp(ap: bool, out: &mut [u8; 16]) -> usize { web::address(ap, out) }
"""
    keys = "\n".join(line for line in buttons.splitlines()
                      if line.startswith(("pub(crate) const BACK:", "pub(crate) const PRESS:")))
    code = code.replace("WRITER", writer)
    code = code.replace("READ", sample).replace("ADDRESS", address).replace("STATION", station)
    path = work / "input.rs"
    path.write_text(code.replace("FIELDS", fields).replace("KEYS", keys).replace("SAMPLER", src))
    obj = work / "input.o"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=lib", "--emit=obj", "-O",
                    "-Cpanic=abort", path, "-o", obj], check=True)
    return obj


def crypto(work, archive, faulty):
    # Link the current RPC directly, apart from the historical app-test service table.
    src = ROOT / "rust/crates/xp-ffi/src"
    web = (src / "web.rs").read_text()
    rpc = (src / "web/rpc.rs").read_text()
    begin = between(rpc, "pub(super) struct RpcRequest", "    pub(super) fn headers")
    send = between(rpc, "    pub(super) fn send(&self", "/// # Safety")
    owner = rpc[rpc.index("// SAFETY: All calls below"):]
    owner = change(owner, "let bytes = xp_web_bytes_new(len);",
                   "next_loan(slot, len); let bytes = xp_web_bytes_new(len);")
    owner = change(owner, "            bytes\n        }", "            loaned(!bytes.is_null()); bytes\n        }")
    owner = change(owner, "self.release(true);", "unsafe { deleting() }; self.release(true);")
    owner = change(owner, "c.loans.release(false);", "before_clear(sdk.as_ptr()); c.loans.release(false);")
    if faulty:
        owner = change(owner, "if reverse { 3 - i } else { i }", "if reverse { i } else { 3 - i }")
        owner = change(owner, "xp_web_bytes_new(len)", "xp_web_bytes_new(len + usize::from(len == 4096))")
    units = [
        "#![allow(dead_code)]", "extern crate alloc;",
        f'#[path="{src}/json.rs"] mod json;',
        f'#[path="{src}/json_value.rs"] mod json_value;',
        f'#[path="{src}/json_slice.rs"] mod json_slice;',
        f'#[path="{src}/web/json_output.rs"] mod json_output;',
        "use core::ffi::{c_char, c_void}; type Result<T> = core::result::Result<T, ()>;",
        between(web, "#[repr(C)]\n#[derive(Clone, Copy)]\npub struct Span", "\nunsafe extern"),
        between(web, "#[repr(u32)]\n#[derive(Clone, Copy)]\nenum Io", "    fn memory_error"),
        between(web, "    fn send(&self, status:", "    #[inline"),
        between(web, "    fn watchdog(&self)", "    fn stream(&self)"), "}",
        between(web, "struct Output<'a>", "    fn quoted(&mut self, bytes:"), "}",
        between(web, "fn c_bytes(", "fn component("), "mod rpc { use super::*; use core::ffi::CStr;",
        "use crate::json::Value;", between(rpc, "#[repr(C)]\npub struct Rpc", "#[repr(C)]\n#[derive"),
        begin, send, owner, (HERE / "crypto.rs").read_text(), "}",
    ]
    path = work / "request.rs"
    path.write_text("\n".join(units))
    deps = archive.parent / "deps"
    core, = deps.glob("libxp_core-*.rlib")
    lib = work / "librequest.a"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=staticlib", "-Cpanic=abort", "-Clto", "-O",
                    "--extern", f"xp_core={core}", "-L", f"dependency={deps}", path, "-o", lib], check=True)
    return lib


def capture(work, code, archive, faulty=False):
    (work / "Native.inc").write_text(code)
    binary = work / "probe"
    subprocess.run([*cxx_command(), "-std=c++20", "-O1", "-UNDEBUG", "-I", ROOT,
                    "-I", work, HERE / "Probe.cpp", sampler(work, faulty), *rust_link_flags(crypto(work, archive, faulty)), "-o", binary], check=True)
    return subprocess.check_output([binary], text=True).splitlines()


def expected_input():
    for action in range(13):
        for mask in range(8):
            held, pressed, home = (mask >> i & 1 for i in range(3))
            for seed in (0, 2):
                yield (f"I {action}/{mask}/{seed} held={held} pressed({action})={pressed} "
                       f"home({action})={home} result={held or seed},{pressed or seed},{home}")


def difference(expected, actual):
    for i, (before, after) in enumerate(zip_longest(expected, actual), 1):
        if before != after:
            return f"case {i} differs\nexpected {before}\nobserved {after}"
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--faults", action="store_true", help="also compile five planted changes")
    args = parser.parse_args()
    expected = (HERE / "native.golden").read_text().splitlines() + list(expected_input())
    with tempfile.TemporaryDirectory() as tmp:
        code = physical()
        actual = capture(Path(tmp), code, args.archive)
        mismatch = difference(expected, actual)
        if mismatch:
            raise SystemExit(mismatch)
        print(f"{len(expected)} ordered transcripts equal")
        if args.faults:
            wrong = capture(Path(tmp), planted(code), args.archive, faulty=True)
            if len(wrong) != len(expected):
                raise SystemExit("fault run lost cases")
            # Each witness is affected by only one edit in the second build.
            for case, witness in (("C replace ", "clear=0/0/0/0 release=3/14"),
                                  ("C limit ", "allocate=3/4097"),
                                  ("N join ", "mode=1 persistent=0"),
                                  ("N picker ", " ap bytes="),
                                  ("I 0/0/0 ", "pressed(0)=0 held=0")):
                i = next(i for i, row in enumerate(expected) if row.startswith(case))
                if witness not in wrong[i] or not difference([expected[i]], [wrong[i]]):
                    raise SystemExit(f"missed planted change in {case}")
                print(f"rejected planted change in {case.strip()} ({witness})")


if __name__ == "__main__":
    main()
