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
        between(web, "size_t xp_web_ip(", "uint32_t xp_web_radio_mode("),
        'extern "C" ' + between(web, "bool xp_web_sample_back(", "XpWebText xp_web_version("),
    ]
    # Keep the picker table's native lambdas, including both status branches.
    join = between(picker, "[](const char* ssid,", "},\n") + "}"
    status = between(picker, "[] {\n#ifdef CROSSPOINT_UI_ORACLE", "},\n") + "}"
    ip = between(picker, "[](char out[16])", "},\n") + "}"
    out.extend([f"const auto joinStation = {join};", f"const auto pickerIp = {ip};",
                f"const auto status = {status};", "#define CROSSPOINT_UI_ORACLE",
                f"const auto oracleStatus = {status};", "#undef CROSSPOINT_UI_ORACLE"])

    # A stateful deleter observes real unique_ptr replacement, reset and destruction.
    code = change("\n".join(out), "std::unique_ptr<uint8_t[]> buffers", "Slot buffers")
    code = change(code, "makeUniqueNoThrow<uint8_t[]>(n)", "loan(slot, n)")
    code = change(code, "makeUniqueNoThrow<Aes>()", "aesContext()")
    code = change(code, "return new (std::nothrow) CryptoBuffers;",
                  "return refuseContext ? nullptr : new (std::nothrow) CryptoBuffers;")
    for field in ("first", "second", "password", "encoded"):
        operation = f"swap(b.{field});" if field != "encoded" else "b.encoded = static_cast<const char*>(nullptr);"
        code = change(code, operation, operation + f' event("clear-{field}");')
    return code


def planted(source):
    source = change(source, "for (auto& buffer : b.buffers) buffer.reset();",
                    "for (int i = 3; i >= 0; --i) b.buffers[i].reset();")
    source = change(source, "loan(slot, n)", "loan(slot, n + (n == 4096))")
    setup = between(source, "WiFi.persistent(false);", "WiFi.disconnect(")
    source = change(source, setup, "WiFi.mode(WIFI_STA); WiFi.persistent(false); ")
    source = change(source, "IPAddress ip = WiFi.localIP();", "IPAddress ip = WiFi.softAPIP();")
    return source


def sampler(work, faulty):
    # INPUT2 split the sampler. Keep the live Rust ordering and stub only its frame reads.
    app = ROOT / "rust/crates/xp-ffi/src/app"
    src = between((app / "web_services.rs").read_text(), "unsafe fn back(", "/// The Home gesture")
    if faulty:
        held = between(src, "    if buttons::held", "    if buttons::edge")
        pressed = between(src, "    if buttons::edge", "    xp_web_sample_back")
        src = change(src, held + pressed, pressed + held)
    model = (ROOT / "rust/crates/xp-ui/src/model.rs").read_text()
    fields = between(model, "#[repr(C)]", "pub const CONFIRM")
    buttons = (app / "buttons.rs").read_text()
    code = r"""
#![no_std]
mod xp_ui { pub mod model { FIELDS } }
mod buttons {
    KEYS
    unsafe extern "C" {
        pub safe fn held(key: u8) -> bool;
        pub safe fn edge(key: u8, kind: u8, home: u8) -> bool;
    }
}
unsafe extern "C" {
    fn xp_web_sample_back(home: u8) -> bool;
    fn home_action() -> u8;
}
SAMPLER
#[no_mangle]
pub unsafe extern "C" fn sample(input: &mut xp_ui::model::Input) -> bool { back(input) }
"""
    keys = "\n".join(line for line in buttons.splitlines()
                      if line.startswith(("pub(crate) const BACK:", "pub(crate) const PRESS:")))
    path = work / "input.rs"
    path.write_text(code.replace("FIELDS", fields).replace("KEYS", keys).replace("SAMPLER", src))
    obj = work / "input.o"
    subprocess.run(["rustc", "--edition=2021", "--crate-type=lib", "--emit=obj", "-O",
                    "-Cpanic=abort", path, "-o", obj], check=True)
    return obj


def capture(work, code, archive, faulty=False):
    (work / "Native.inc").write_text(code)
    binary = work / "probe"
    subprocess.run([*cxx_command(), "-std=c++20", "-O1", "-UNDEBUG", "-I", ROOT,
                    "-I", work, HERE / "Probe.cpp", sampler(work, faulty), *rust_link_flags(archive), "-o", binary], check=True)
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
