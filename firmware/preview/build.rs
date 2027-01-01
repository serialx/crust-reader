//! Only the preview targets take these shared sections. A Rust include! in
//! the original modules would move their debug locations and panic sites,
//! and hence the ELF hash stored by the installed bootloader in the BIN.
//! Select complete items, never line numbers. A moved boundary fails the build.
#[path = "../board/build.rs"]
mod board;
use std::{env, fs, path::PathBuf};

fn section<'a>(source: &'a str, first: &str, limit: &str) -> &'a str {
    let unique = |marker: &str| {
        assert_eq!(
            source.matches(marker).count(),
            1,
            "ambiguous or missing {marker}"
        );
        source.find(marker).unwrap()
    };
    &source[unique(first)..unique(limit)]
}

fn main() {
    board::main();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let device = include_str!("../board/src/device/mod.rs");
    let guest = section(device, "fn start_guest(", "fn constructors(");
    let renderer = section(device, "fn start_render(", "static SERIAL_OPEN:");
    // Buffered panels put the larger drawing stack on the application thread.
    assert_eq!(guest.matches("Stack<16384>").count(), 1);
    let guest = guest.replace("Stack<16384>", "Stack<24576>");
    fs::write(out.join("threads.rs"), guest + renderer).unwrap();

    let hw = include_str!("../board/src/device/hardware.rs");
    let requests = [
        section(
            hw,
            "const ERROR:",
            "#[unsafe(no_mangle)]\nunsafe extern \"C\" fn board_panel",
        ),
        section(hw, "static KEYS:", "type Pad ="),
        section(
            hw,
            "#[unsafe(no_mangle)]\nextern \"C\" fn board_sample",
            "// Returned by value",
        ),
        section(
            hw,
            "#[unsafe(no_mangle)]\nextern \"C\" fn board_battery",
            "// SDCardManager",
        ),
        section(hw, "const CONFIRM_START:", "fn stored_board("),
        section(
            hw,
            "#[unsafe(no_mangle)]\nextern \"C\" fn xp_secret_lock",
            "#[unsafe(no_mangle)]\nunsafe extern \"C\" fn board_font",
        ),
        "fn settings_request(r: &mut Request, floor: &mut crust_board::clock_floor::ClockFloor) -> u64 { match r.op {",
        section(hw, "35 => updates::settings(", "39 if x3 =>"),
        "_ => unreachable!(), } }",
    ];
    fs::write(out.join("requests.rs"), requests.join("\n")).unwrap();
}
